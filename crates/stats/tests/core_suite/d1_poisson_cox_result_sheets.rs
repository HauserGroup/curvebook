//! D1 result-sheet oracle checks for Poisson GLM and Cox PH regression.
//!
//! Reference values were generated independently with R 4.5.2 (`stats::glm` and
//! `survival` 3.8-3) via `reference/poisson_cox_result_sheet.R`. The Rust tests run
//! offline against the full-precision stored R outputs.
//!
//! Model settings and case-design provenance:
//! - Poisson GLM (design modeled on UCLA OARC Poisson regression walkthrough,
//!   <https://stats.oarc.ucla.edu/r/dae/poisson-regression/>, and R `stats::summary.glm`,
//!   <https://search.r-project.org/R/refmans/stats/help/summary.glm.html>):
//!   `stats::glm(..., family = poisson(link = "log"), control = glm.control(epsilon = 1e-14, maxit = 100))`,
//!   inference via `summary(..., dispersion = 1)` (model-based SEs, Wald z and p), and
//!   95% Wald rate-ratio intervals `exp(confint.default(..., level = 0.95))`.
//! - Cox PH (design modeled on UCLA OARC survival walkthrough,
//!   <https://stats.oarc.ucla.edu/wp-content/uploads/2025/02/survival_r_full.html>, and R `survival`,
//!   <https://cran.r-project.org/web/packages/survival/refman/survival.html>):
//!   `survival::coxph(Surv(time, status) ~ regimen + biomarker, ties = ...)` across `efron`,
//!   `breslow`, and `exact`, 95% Wald HR intervals, likelihood-ratio chi-square, and Efron
//!   baseline `H_0(t)` / `S_0(t)` from `survfit` evaluated at retained design-column means.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, CoxTieMethod, DataSheet, GlmFamily, GlmSpec, MultipleVariablesTable, ResultCell,
    ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SurvivalAnalysisSpec, TableArchetype, VariableRole,
};
use curvebook_stats::run_analysis;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

// Poisson IRLS terminates once log-likelihood change < 1e-9 and step < 1e-7
// (`crates/stats/src/regression.rs`), while R uses deviance epsilon = 1e-14.
// Observed differences across estimates, model-based SEs (dispersion = 1), Wald stats,
// rate ratios, Wald CIs, residual deviance, and row residuals stay within 1e-9.
const POISSON_ABS_TOL: f64 = 1e-9;
const POISSON_REL_TOL: f64 = 1e-9;

fn tab_by_id<'a>(sheet: &'a ResultSheet, id: &str) -> Option<&'a ResultTab> {
    sheet.tabs.iter().find(|t| t.id == id)
}

fn scalar_val(sheet: &ResultSheet, key: &str) -> Option<f64> {
    sheet.scalars.iter().find(|s| s.key == key).map(|s| s.value)
}

fn cell_num(cell: &ResultCell, label: &str) -> f64 {
    let Some(value) = cell.as_f64() else {
        assert!(cell.as_f64().is_some(), "{label}: expected Number or Integer cell, got {cell:?}");
        return f64::NAN;
    };
    value
}

fn cell_p_val(cell: &ResultCell, label: &str) -> f64 {
    let ResultCell::PValue { raw, .. } = cell else {
        assert!(matches!(cell, ResultCell::PValue { .. }), "{label}: expected PValue cell, got {cell:?}");
        return f64::NAN;
    };
    *raw
}

fn cell_ci(cell: &ResultCell, label: &str) -> (f64, f64) {
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = cell else {
        assert!(
            matches!(cell, ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }),
            "{label}: expected finite ConfidenceInterval cell, got {cell:?}"
        );
        return (f64::NAN, f64::NAN);
    };
    (*lo, *hi)
}

#[test]
fn poisson_glm_result_sheet_matches_r_with_explicit_reference_and_zeros() {
    let events = [0.0, 1.0, 6.0, 3.0, 0.0, 2.0, 0.0, 4.0, 2.0, 3.0, 1.0, 12.0, 0.0, 2.0, 7.0, 0.0, 7.0, 15.0, 3.0, 4.0, 8.0];
    let programs = [
        "Control",
        "Focused",
        "Intensive",
        "Control",
        "Focused",
        "Intensive",
        "Control",
        "Focused",
        "Intensive",
        "Control",
        "Focused",
        "Intensive",
        "Control",
        "Focused",
        "Intensive",
        "Control",
        "Focused",
        "Intensive",
        "Control",
        "Focused",
        "Intensive",
    ];
    let scores = [0.8, 1.5, 1.2, 2.4, 0.9, 2.1, 1.6, 2.8, 1.9, 3.2, 3.6, 3.4, 2.9, 1.4, 3.1, 4.1, 4.3, 4.5, 3.7, 4.8, 4.0];

    let n = events.len();
    let mut mv = MultipleVariablesTable::new(3, n).unwrap();
    mv.variables[0].title = String::from("Events");
    mv.variables[1].title = String::from("Program");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Score");

    for r in 0..n {
        mv.variables[0].cells[r] = Cell::number(events[r]);
        mv.variables[1].cells[r] = Cell::text(programs[r]);
        mv.variables[2].cells[r] = Cell::number(scores[r]);
    }
    assert_eq!(mv.variables[1].ordered_levels().first().map(|s| s.level.as_str()), Some("Control"), "Focused must be a non-default reference level");

    let sheet = DataSheet::new(SheetId::new("pois-oracle-data"), "Poisson oracle data", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("pois-oracle-res"),
        SheetId::new("pois-oracle-data"),
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Poisson,
            response_column: 0,
            predictor_columns: vec![1, 2],
            reference_levels: vec![(1, String::from("Focused"))],
            compute_vif: false,
            ..Default::default()
        }),
    )
    .unwrap();

    let result = run_analysis(&sheet, &spec).unwrap();
    assert_eq!(result.status, ResultStatus::UpToDate);
    let eq_chk =
        result.checklist.iter().find(|c| c.assumption == "Equidispersion assumption (Poisson)").expect("missing equidispersion checklist item");
    assert_eq!(eq_chk.status, ChecklistStatus::Pass);

    // Parameter estimates, model-based SEs (dispersion = 1), Wald z/p, RRs, and 95% Wald CIs.
    let params_tab = tab_by_id(&result, "glm-poisson-params").unwrap();
    assert_eq!(params_tab.kind, ResultTabKind::ParametersAndConfidenceIntervals);
    assert_eq!(params_tab.column_headers, vec!["beta", "SE", "Wald z", "P value", "Rate Ratio", "95% CI (RR)"]);
    assert_eq!(
        params_tab.row_labels,
        vec![
            String::from("Intercept"),
            String::from("Program[Control vs Focused]"),
            String::from("Program[Intensive vs Focused]"),
            String::from("Score"),
        ]
    );

    let expected_params = [
        (
            "Intercept",
            -0.435_243_997_400_681_65,
            0.441_453_100_217_549_2,
            -0.985_934_852_844_373_1,
            0.324_165_082_648_330_44,
            0.647_106_755_447_511_6,
            0.272_402_051_184_122_25,
            1.537_239_353_101_514_3,
        ),
        (
            "Program[Control vs Focused]",
            -0.619_363_020_260_221,
            0.407_691_339_821_340_4,
            -1.519_195_920_452_075_5,
            0.128_713_187_891_596_3,
            0.538_287_206_459_370_6,
            0.242_095_412_713_097_62,
            1.196_855_047_316_462_5,
        ),
        (
            "Program[Intensive vs Focused]",
            1.026_899_479_357_497,
            0.268_887_226_910_024_37,
            3.819_071_255_850_767_3,
            0.000_133_955_067_224_212_53,
            2.792_394_521_996_209,
            1.648_540_248_917_798_3,
            4.729_922_227_615_108,
        ),
        (
            "Score",
            0.448_555_892_660_485_3,
            0.104_706_533_019_100_81,
            4.283_934_151_259_298,
            1.836_172_767_687_327_2e-5,
            1.566_049_008_880_739_3,
            1.275_495_663_814_082,
            1.922_789_365_573_121_4,
        ),
    ];

    assert_eq!(params_tab.rows.len(), expected_params.len());
    for (i, (label, beta, se, z, p, rr, ci_lo, ci_hi)) in expected_params.into_iter().enumerate() {
        let row = &params_tab.rows[i];
        assert_approx_eq(cell_num(&row[0], label), beta, POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} beta"));
        assert_approx_eq(cell_num(&row[1], label), se, POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} se"));
        assert_approx_eq(cell_num(&row[2], label), z, POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} wald z"));
        assert_approx_eq(cell_p_val(&row[3], label), p, POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} p"));
        assert_approx_eq(cell_num(&row[4], label), rr, POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} RR"));
        let (actual_lo, actual_hi) = cell_ci(&row[5], label);
        assert_approx_eq(actual_lo, ci_lo, POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} RR CI lo"));
        assert_approx_eq(actual_hi, ci_hi, POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} RR CI hi"));
    }

    // oracle: R 4.6.1 deviance(glm(events ~ program + score, family = poisson("log")))
    assert_approx_eq(
        scalar_val(&result, "Residual deviance").unwrap(),
        29.040_380_050_132_644,
        POISSON_ABS_TOL,
        POISSON_REL_TOL,
        "residual deviance",
    );
    // oracle: R 4.6.1 sum(residuals(fit, type = "pearson")^2) / df.residual(fit)
    assert_approx_eq(
        scalar_val(&result, "Pearson dispersion").unwrap(),
        1.478_894_596_761_119_6,
        POISSON_ABS_TOL,
        POISSON_REL_TOL,
        "pearson dispersion",
    );
    // oracle: R 4.6.1 AIC(glm(events ~ program + score, family = poisson("log")))
    assert_approx_eq(scalar_val(&result, "AIC").unwrap(), 88.492_935_463_225_68, POISSON_ABS_TOL, POISSON_REL_TOL, "poisson AIC");

    // Fitted counts, Pearson residuals, deviance residuals, and row order preservation.
    let resid_tab = tab_by_id(&result, "glm-poisson-residuals").unwrap();
    assert_eq!(resid_tab.kind, ResultTabKind::Residuals);
    assert_eq!(resid_tab.column_headers, vec!["Observed Y", "Predicted count", "Pearson residual", "Deviance residual"]);
    let expected_row_labels: Vec<String> = (1..=n).map(|r| format!("Row {r}")).collect();
    assert_eq!(resid_tab.row_labels, expected_row_labels);

    let expected_fitted = [
        0.498_694_146_741_356_2,
        1.268_188_927_782_523_1,
        3.095_416_760_561_887_4,
        1.022_169_290_887_176_5,
        0.968_948_618_281_806_1,
        4.634_938_158_045_648,
        0.713_967_675_979_940_8,
        2.272_118_149_775_1,
        4.237_238_153_071_111,
        1.463_413_673_173_277_4,
        3.252_933_537_614_032_5,
        8.304_068_014_845_994,
        1.279_161_865_719_237_2,
        1.212_560_515_559_684_6,
        7.258_540_308_630_907,
        2.191_249_967_117_619_8,
        4.452_858_907_593_676,
        13.601_186_055_858_053,
        1.831_343_380_381_391_7,
        5.572_391_343_393_183,
        10.868_612_548_986_418,
    ];
    let expected_pearson = [
        -0.706_182_799_805_656_7,
        -0.238_149_056_574_863_32,
        1.650_913_284_016_011,
        1.956_265_072_905_265,
        -0.984_351_877_268_391_2,
        -1.223_907_101_831_862,
        -0.844_966_079_780_686,
        1.146_300_778_531_307_7,
        -1.086_852_928_647_049_6,
        1.270_203_807_136_961_5,
        -1.249_139_049_264_071,
        1.282_562_452_551_426,
        -1.131_000_382_722_851_6,
        0.715_097_857_117_062_1,
        -0.095_962_955_808_006_51,
        -1.480_287_123_201_988_7,
        1.207_072_998_374_325_8,
        0.379_290_148_047_939_3,
        0.863_578_918_508_614_1,
        -0.666_100_622_858_481_8,
        -0.870_131_398_631_653,
    ];
    let expected_deviance = [
        -0.998_693_292_999_764,
        -0.247_382_643_661_502,
        1.460_437_096_922_582_8,
        1.582_545_280_691_026_5,
        -1.392_083_774_980_375_4,
        -1.381_294_180_164_290_2,
        -1.194_962_489_771_073,
        1.033_871_932_165_637_3,
        -1.213_020_328_079_894_1,
        1.110_797_031_522_551_3,
        -1.465_180_071_825_280_3,
        1.201_666_849_232_695_6,
        -1.599_476_080_295_818_1,
        0.653_278_458_288_010_3,
        -0.096_541_261_519_212_1,
        -2.093_442_125_838_505,
        1.113_018_925_000_859,
        0.373_052_512_271_986_2,
        0.789_975_810_815_802,
        -0.701_814_275_138_594,
        -0.913_359_142_544_763_9,
    ];

    assert_eq!(resid_tab.rows.len(), n);
    for i in 0..n {
        let row = &resid_tab.rows[i];
        let label = format!("Row {}", i + 1);
        assert_approx_eq(cell_num(&row[0], &label), events[i], 0.0, 0.0, &format!("{label} observed count"));
        assert_approx_eq(cell_num(&row[1], &label), expected_fitted[i], POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} fitted count"));
        assert_approx_eq(cell_num(&row[2], &label), expected_pearson[i], POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} pearson residual"));
        assert_approx_eq(cell_num(&row[3], &label), expected_deviance[i], POISSON_ABS_TOL, POISSON_REL_TOL, &format!("{label} deviance residual"));
    }
}

#[test]
fn cox_ph_result_sheets_match_r_across_tie_methods_and_efron_baseline() {
    let oracles = CaseFile::from_json_str("crates/stats/tests/oracles/survival_and_cox.json", include_str!("../oracles/survival_and_cox.json"))
        .expect("valid survival_and_cox oracle case file");
    let cid = "cox_result_sheet_ties_and_efron_baseline";
    let case = oracles.case(cid).unwrap();
    let times = case.input_f64_vec(&oracles.file, "time").unwrap();
    let statuses = case.input_f64_vec(&oracles.file, "status").unwrap();
    let regimens = case.input_str_vec(&oracles.file, "regimen").unwrap();
    let biomarkers = case.input_opt_f64_vec(&oracles.file, "biomarker").unwrap();

    let n = times.len();
    let mut mv = MultipleVariablesTable::new(4, n).unwrap();
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("Regimen");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].title = String::from("Biomarker");

    for r in 0..n {
        mv.variables[0].cells[r] = Cell::number(times[r]);
        mv.variables[1].cells[r] = Cell::number(statuses[r]);
        mv.variables[2].cells[r] = Cell::text(regimens[r].as_str());
        mv.variables[3].cells[r] = biomarkers[r].map_or_else(Cell::empty, Cell::number);
    }
    assert_eq!(mv.variables[2].ordered_levels().first().map(|s| s.level.as_str()), Some("Control"), "ArmA must be a non-default reference level");

    // Retained complete-case design-column means must match R's colMeans(model.matrix(fit_efron)).
    let retained_indices: Vec<usize> = (0..n).filter(|&r| biomarkers[r].is_some()).collect();
    assert_eq!(retained_indices.len(), 18);
    let retained_n = retained_indices.len() as f64;
    let mean_ctrl = retained_indices.iter().filter(|&&r| regimens[r] == "Control").count() as f64 / retained_n;
    let mean_arm_b = retained_indices.iter().filter(|&&r| regimens[r] == "ArmB").count() as f64 / retained_n;
    let mean_bio = retained_indices.iter().filter_map(|&r| biomarkers[r]).sum::<f64>() / retained_n;
    oracles.assert_assertion(cid, "design_means", vec![mean_ctrl, mean_arm_b, mean_bio]);

    let sheet = DataSheet::new(SheetId::new("cox-oracle-data"), "Cox oracle data", TableArchetype::MultipleVariables(mv)).unwrap();

    let mut efron_result = None;
    for (tie_method, prefix) in [(CoxTieMethod::Efron, "efron"), (CoxTieMethod::Breslow, "breslow"), (CoxTieMethod::Exact, "exact")] {
        let spec = AnalysisSpec::new(
            SheetId::new(format!("cox-oracle-{tie_method:?}")),
            SheetId::new("cox-oracle-data"),
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 0,
                status_column: 1,
                predictor_columns: vec![2, 3],
                reference_levels: vec![(2, String::from("ArmA"))],
                tie_method,
                formula: None,
                covariate_profiles: Vec::new(),
                nested_comparison: None,
                emit_cox_snell_residuals: false,
                ci_method: Default::default(),
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
            }),
        )
        .unwrap();
        let result = run_analysis(&sheet, &spec).unwrap();
        assert_eq!(result.status, ResultStatus::UpToDate);
        assert_approx_eq(scalar_val(&result, "Converged").unwrap(), 1.0, 0.0, 0.0, &format!("{tie_method:?} converged"));

        // Verify listwise exclusion of Row 8 with missing Biomarker (19 rows -> 18 retained).
        let alignment_chk = result
            .checklist
            .iter()
            .find(|c| c.assumption == "Complete-case row alignment")
            .unwrap_or_else(|| panic!("{tie_method:?}: missing listwise row alignment checklist entry"));
        assert_eq!(alignment_chk.status, ChecklistStatus::Info);
        assert_eq!(alignment_chk.diagnostic_metric.as_deref(), Some("1 row(s) omitted; 18 retained"));
        assert!(alignment_chk.explanation.contains("omitted 1 incomplete or excluded row(s) (18 complete row(s) retained)"));
        assert!(!result.checklist.iter().any(|c| c.assumption == "Numeric input validation"));

        let ph_tab = tab_by_id(&result, "cox-ph").unwrap();
        assert_eq!(ph_tab.kind, ResultTabKind::ParametersAndConfidenceIntervals);
        assert!(
            ph_tab.footnotes.iter().any(|f| f.contains("omitted 1 incomplete or excluded row(s) (18 complete row(s) retained)")),
            "{tie_method:?}: missing listwise footnote in {:?}",
            ph_tab.footnotes
        );
        assert_eq!(ph_tab.column_headers, vec!["beta", "SE", "Wald z", "P value", "Hazard Ratio", "95% CI (HR)", "Schoenfeld P"]);
        assert_eq!(ph_tab.row_labels, vec!["Regimen[Control vs ArmA]", "Regimen[ArmB vs ArmA]", "Biomarker"]);

        oracles.assert_assertion(cid, &format!("{prefix}.lr_chi2"), scalar_val(&result, "Likelihood ratio chi2").unwrap());
        oracles.assert_assertion(cid, &format!("{prefix}.lr_p"), scalar_val(&result, "Likelihood ratio P").unwrap());

        assert_eq!(ph_tab.rows.len(), 3);
        let beta: Vec<f64> = ph_tab.rows.iter().map(|r| cell_num(&r[0], prefix)).collect();
        let se: Vec<f64> = ph_tab.rows.iter().map(|r| cell_num(&r[1], prefix)).collect();
        let wald_z: Vec<f64> = ph_tab.rows.iter().map(|r| cell_num(&r[2], prefix)).collect();
        let p_vals: Vec<f64> = ph_tab.rows.iter().map(|r| cell_p_val(&r[3], prefix)).collect();
        let hr: Vec<f64> = ph_tab.rows.iter().map(|r| cell_num(&r[4], prefix)).collect();
        let (ci_lo, ci_hi): (Vec<f64>, Vec<f64>) = ph_tab.rows.iter().map(|r| cell_ci(&r[5], prefix)).unzip();
        oracles.assert_assertion(cid, &format!("{prefix}.beta"), beta);
        oracles.assert_assertion(cid, &format!("{prefix}.se"), se);
        oracles.assert_assertion(cid, &format!("{prefix}.wald_z"), wald_z);
        oracles.assert_assertion(cid, &format!("{prefix}.p"), p_vals);
        oracles.assert_assertion(cid, &format!("{prefix}.hr"), hr);
        oracles.assert_assertion(cid, &format!("{prefix}.hr_ci_lo"), ci_lo);
        oracles.assert_assertion(cid, &format!("{prefix}.hr_ci_hi"), ci_hi);

        if tie_method == CoxTieMethod::Efron {
            efron_result = Some(result);
        }
    }

    // Efron baseline cumulative hazard H_0(t) and survival S_0(t) at retained design-column means.
    let efron = efron_result.unwrap();
    let base_tab = tab_by_id(&efron, "cox-baseline-survival").unwrap();
    assert_eq!(base_tab.kind, ResultTabKind::BaselineSurvival);
    assert_eq!(base_tab.column_headers, vec!["Time", "Cumulative Hazard H0(t)", "Baseline Survival S0(t)"]);
    assert!(base_tab.footnotes.iter().any(|f| f.contains("sample covariate means")));

    assert_eq!(base_tab.rows.len(), 11);
    assert_approx_eq(cell_num(&base_tab.rows[0][0], "t0"), 0.0, 0.0, 0.0, "baseline t=0");
    assert_approx_eq(cell_num(&base_tab.rows[0][1], "H0(0)"), 0.0, 0.0, 0.0, "baseline H0(0)");
    assert_approx_eq(cell_num(&base_tab.rows[0][2], "S0(0)"), 1.0, 0.0, 0.0, "baseline S0(0)");

    let base_curve =
        efron.fitted_curves.iter().find(|c| c.equation_id == "cox_baseline" && c.data_set_index == 0).expect("missing cox_baseline overlay");
    assert_eq!(base_curve.points.len(), 11);
    assert_approx_eq(base_curve.points[0].x, 0.0, 0.0, 0.0, "baseline curve t=0");
    assert_approx_eq(base_curve.points[0].y, 1.0, 0.0, 0.0, "baseline curve S0(0)");

    let tab_times: Vec<f64> = base_tab.rows[1..].iter().map(|r| cell_num(&r[0], "time")).collect();
    let tab_h0: Vec<f64> = base_tab.rows[1..].iter().map(|r| cell_num(&r[1], "H0")).collect();
    let tab_s0: Vec<f64> = base_tab.rows[1..].iter().map(|r| cell_num(&r[2], "S0")).collect();
    let curve_times: Vec<f64> = base_curve.points[1..].iter().map(|p| p.x).collect();
    let curve_s0: Vec<f64> = base_curve.points[1..].iter().map(|p| p.y).collect();
    oracles.assert_assertion(cid, "efron.baseline_times", tab_times);
    oracles.assert_assertion(cid, "efron.baseline_cumhaz", tab_h0);
    oracles.assert_assertion(cid, "efron.baseline_surv", tab_s0);
    oracles.assert_assertion(cid, "efron.baseline_times", curve_times);
    oracles.assert_assertion(cid, "efron.baseline_surv", curve_s0);
}
