//! Linear, logistic, and Poisson GLM, Passing-Bablok regression, collinearity/separation guards,
//! and XY trapezoidal AUC tests.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::common::{
    assert_close, assert_close as assert_approx, assert_diagnostics_only, cell_num, cell_p, cell_p as cell_p_val, mv_cells_sheet, mv_num_sheet,
    run_kind, run_kind_sel, scalar, scalar_ds as scalar_value, scalar_opt, tab_by_id, xy_multi_sheet, xy_sheet,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, GlmFamily, GlmSpec, PassingBablokSpec, ResultCell,
    ResultTabKind, SheetId, SubcolumnMode, TableArchetype, VariableRole, XyTable,
};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::rng::DeterministicRng;
use curvebook_math::{ConfidenceLevel, MathError, SafeClamp};
use curvebook_stats_regression::glm_ext::{compute_negbin_diagnostics, profile_ci_negbin};
use curvebook_stats_regression::regression::{
    PASSING_BABLOK_CANCEL_CHECK_INTERVAL, PASSING_BABLOK_MAX_N, PASSING_BABLOK_MAX_PAIRS, PASSING_BABLOK_MAX_SLOPE_BYTES, multiple_linear_regression,
    multiple_logistic_regression, multiple_negbin_regression, multiple_poisson_regression, passing_bablok_regression,
    passing_bablok_regression_cancellable,
};
use curvebook_stats_regression::{CancellableStatsError, StatsError, run_regression_analysis_cancellable as run_analysis_cancellable};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn load_glm_nb_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/glm_and_nb_oracles.json",
        include_str!("../../../stats/tests/oracles/glm_and_nb_oracles.json"),
    )
    .expect("valid R 4.6.1 GLM/NB oracle case file")
}

fn load_glm_nb_legacy_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/glm_and_nb.json", include_str!("../../../stats/tests/oracles/glm_and_nb.json"))
        .expect("valid legacy R 4.5.2 GLM/NB oracle case file")
}

fn glm_kind(family: GlmFamily, resp: usize, preds: Vec<usize>, refs: Vec<(usize, String)>, vif: bool) -> AnalysisKind {
    AnalysisKind::GeneralizedLinearModel(GlmSpec {
        family,
        response_column: resp,
        predictor_columns: preds,
        reference_levels: refs,
        compute_vif: vif,
        ..Default::default()
    })
}
#[test]
fn audit_13_15_64_86_96_120_glm_linear_reference_levels_and_wampler() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. XY GLM selection & validation (#13) + source row indices (#15) + XY RawReplicates extraction (#120).
    let xs6 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let xy_sh = xy_multi_sheet("xyg", &xs6, &[("Null", &[1.5, 2.0, 2.5, 3.0, 3.5, 4.0]), ("Steep", &[15.0, 25.0, 35.0, 45.0, 55.0, 65.0])]);
    assert_approx_eq(
        cell_num(
            &tab_by_id(&run_kind_sel(&xy_sh, glm_kind(GlmFamily::Linear, 0, vec![0], vec![], false), vec![1]).unwrap(), "glm-linear-params").rows[1]
                [0],
        ),
        10.0,
        1e-10,
        1e-10,
        "sel=[1]",
    );
    assert_approx_eq(
        cell_num(&tab_by_id(&run_kind(&xy_sh, glm_kind(GlmFamily::Linear, 1, vec![0], vec![], false)).unwrap(), "glm-linear-params").rows[1][0]),
        10.0,
        1e-10,
        1e-10,
        "resp=1",
    );
    assert!(matches!(run_kind(&xy_sh, glm_kind(GlmFamily::Linear, 9, vec![0], vec![], false)), Err(StatsError::MissingColumn { index: 9 })));
    assert!(matches!(
        run_kind_sel(&xy_sh, glm_kind(GlmFamily::Linear, 0, vec![0], vec![], false), vec![9]),
        Err(StatsError::MissingColumn { index: 9 })
    ));
    assert!(matches!(run_kind(&xy_sh, glm_kind(GlmFamily::Linear, 0, vec![], vec![], false)), Err(StatsError::InsufficientSampleSize { .. })));
    assert!(matches!(run_kind(&xy_sh, glm_kind(GlmFamily::Linear, 0, vec![4], vec![], false)), Err(StatsError::MissingColumn { index: 4 })));
    assert!(matches!(
        run_kind(&xy_sh, glm_kind(GlmFamily::Linear, 0, vec![0, 1], vec![], false)),
        Err(StatsError::InvalidParameter { name: "predictor_columns", .. })
    ));

    let x_cells: Vec<Cell> = xs6.iter().enumerate().map(|(r, &x)| if r == 4 { Cell::excluded_number(x) } else { Cell::number(x) }).collect();
    for (fam, ys, tid) in [
        (GlmFamily::Linear, [2.0, 999.0, 6.1, 7.9, 10.2, 12.1], "glm-linear-residuals"),
        (GlmFamily::Logistic, [0.0, 1.0, 0.0, 1.0, 0.0, 1.0], "glm-logistic-predictions"),
        (GlmFamily::Poisson, [1.0, 9.0, 3.0, 6.0, 8.0, 14.0], "glm-poisson-residuals"),
    ] {
        let y_cells: Vec<Cell> = ys.iter().enumerate().map(|(r, &y)| if r == 1 { Cell::empty() } else { Cell::number(y) }).collect();
        let sh = mv_cells_sheet("mvr", &[("Y", None, &y_cells), ("X", None, &x_cells)]);
        assert_eq!(
            tab_by_id(&run_kind(&sh, glm_kind(fam, 0, vec![1], vec![], false)).unwrap(), tid).row_labels,
            vec!["Row 1", "Row 3", "Row 4", "Row 6"]
        );
    }

    let reps_all = [
        (GlmFamily::Linear, [[2.0, 2.4, 2.8], [4.1, 4.5, 4.9], [6.0, 6.4, 6.8], [8.2, 8.6, 9.0]], "glm-linear-residuals", "glm-linear-params"),
        (
            GlmFamily::Logistic,
            [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0]],
            "glm-logistic-predictions",
            "glm-logistic-params",
        ),
        (GlmFamily::Poisson, [[1.0, 2.0, 1.0], [3.0, 4.0, 3.0], [6.0, 8.0, 7.0], [14.0, 16.0, 15.0]], "glm-poisson-residuals", "glm-poisson-params"),
    ];
    for (fam, reps, rid, pid) in reps_all {
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 4).unwrap();
        let (mut fx, mut fy) = (Vec::new(), Vec::new());
        for r in 0..4 {
            let xv = (r + 1) as f64;
            xy.set_x_cell(r, Cell::number(xv)).unwrap();
            for s in 0..3 {
                if r == 1 && s == 1 {
                    xy.data_sets[0].cells[r][s] = Cell::excluded_number(999.0);
                } else {
                    xy.data_sets[0].cells[r][s] = Cell::number(reps[r][s]);
                    fx.extend_from_slice(&[1.0, xv]);
                    fy.push(reps[r][s]);
                }
            }
        }
        let res = run_kind(&DataSheet::new("xyr", "XYR", TableArchetype::Xy(xy)).unwrap(), glm_kind(fam, 0, vec![0], vec![], false)).unwrap();
        let rt = tab_by_id(&res, rid);
        assert_eq!((rt.rows.len(), rt.row_labels[0].as_str(), rt.row_labels[4].as_str()), (11, "Row 1 (rep 1)", "Row 2 (rep 3)"));
        let xm = DenseMatrix::from_row_major(11, 2, fx).unwrap();
        let nm = ["Intercept".into(), "Dose".into()];
        let exp_s = match fam {
            GlmFamily::Linear => multiple_linear_regression(&xm, &fy, &nm, true, false, conf).unwrap().terms[1].estimate,
            GlmFamily::Logistic => multiple_logistic_regression(&xm, &fy, &nm, false, conf).unwrap().terms[1].beta,
            GlmFamily::Poisson => multiple_poisson_regression(&xm, &fy, &nm, false, conf).unwrap().terms[1].beta,
            GlmFamily::NegativeBinomial => multiple_negbin_regression(&xm, &fy, &nm, false, conf).unwrap().terms[1].beta,
        };
        assert_close(cell_num(&tab_by_id(&res, pid).rows[1][0]), exp_s, 1e-10, "XY replicate slope");
    }
}
#[test]
fn audit_64_86_96_glm_aliased_exact_fit_reference_levels_and_wampler() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let xs6 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    // 2. Aliased columns (#64), exact linear fit (#86), absent reference level (#96), no-intercept VIF (FA-SEC06-08), joint multi-df Type III (R2-S02-15), Wampler Dot2/DW.
    let x1 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let y_a: Vec<f64> = x1.iter().zip([0.05, -0.08, 0.04, -0.02, 0.07, -0.06, 0.03, -0.03]).map(|(&x, e)| 1.0 + 2.0 * x + e).collect();
    let mlr = multiple_linear_regression(
        &DenseMatrix::from_row_major(8, 3, (0..8).flat_map(|i| [1.0, x1[i], x1[i]]).collect()).unwrap(),
        &y_a,
        &["Int".into(), "X1".into(), "X2".into()],
        true,
        true,
        conf,
    )
    .unwrap();
    let ai = mlr.aliased_columns.iter().position(|&a| a).unwrap();
    assert_eq!(mlr.rank, 2);
    assert!(mlr.terms[ai].estimate.is_nan() && mlr.terms[ai].vif.is_none());
    assert_close(mlr.terms[3 - ai].estimate, 2.0, 0.05, "unhalved retained slope");
    let sh_al = mv_num_sheet("al", &[("Y", &y_a), ("X1", &x1), ("X2", &x1)]);
    let r_al = run_kind(&sh_al, glm_kind(GlmFamily::Linear, 0, vec![1, 2], vec![], true)).unwrap();
    assert!(matches!(&tab_by_id(&r_al, "glm-linear-params").rows[ai][0], ResultCell::Text(s) if s == "Aliased"));

    let ey: Vec<f64> = xs6.iter().map(|&x| 1.0 + 2.0 * x).collect();
    let ex = multiple_linear_regression(
        &DenseMatrix::from_row_major(6, 2, xs6.iter().flat_map(|&x| [1.0, x]).collect()).unwrap(),
        &ey,
        &["Int".into(), "x".into()],
        true,
        false,
        conf,
    )
    .unwrap();
    assert!(ex.rss.abs() < 1e-24 && ex.terms[1].t_statistic.is_nan() && ex.terms[1].p_value.is_nan());
    let r_ex = run_kind(&xy_sheet("ex", &xs6, &ey), glm_kind(GlmFamily::Linear, 0, vec![0], vec![], false)).unwrap();
    assert!(matches!(tab_by_id(&r_ex, "glm-linear-params").rows[1][2], ResultCell::Empty));

    let arms: Vec<Cell> = (0..8).map(|r| Cell::text(if r % 2 == 0 { "Control" } else { "Treated" })).collect();
    let sh_ref = mv_cells_sheet(
        "ref",
        &[
            ("T", None, &(0..8).map(|r| Cell::number((r + 2) as f64)).collect::<Vec<_>>()),
            ("E", None, &(0..8).map(|r| Cell::number(if r % 3 == 0 { 0.0 } else { 1.0 })).collect::<Vec<_>>()),
            ("D", None, &(0..8).map(|r| Cell::number(r as f64 * 0.5)).collect::<Vec<_>>()),
            ("Arm", Some(VariableRole::Categorical), &arms),
        ],
    );
    assert!(matches!(
        run_kind(&sh_ref, glm_kind(GlmFamily::Linear, 0, vec![2, 3], vec![(3, "ctrl".into())], false)),
        Err(StatsError::InvalidParameter { name: "reference_levels", .. })
    ));
    assert!(matches!(
        run_kind(&sh_ref, glm_kind(GlmFamily::Linear, 0, vec![2, 3], vec![(9, "Control".into())], false)),
        Err(StatsError::MissingColumn { index: 9 })
    ));

    let x2_v: Vec<f64> = xs6.iter().zip([0.001, -0.001, 0.002, -0.002, 0.001, -0.001]).map(|(&x, j)| 1007.0 - x + j).collect();
    let y_v: Vec<f64> = xs6.iter().zip(&x2_v).map(|(&a, &b)| 2.0 * a + 0.5 * b + 1.0).collect();
    let vif_i = multiple_linear_regression(
        &DenseMatrix::from_row_major(6, 3, (0..6).flat_map(|i| [1.0, xs6[i], x2_v[i]]).collect()).unwrap(),
        &y_v,
        &["I".into(), "X1".into(), "X2".into()],
        true,
        true,
        conf,
    )
    .unwrap()
    .terms[1]
        .vif
        .unwrap();
    let mlr_ni = multiple_linear_regression(
        &DenseMatrix::from_row_major(6, 2, (0..6).flat_map(|i| [xs6[i], x2_v[i]]).collect()).unwrap(),
        &y_v,
        &["X1".into(), "X2".into()],
        false,
        true,
        conf,
    )
    .unwrap();
    assert!(mlr_ni.terms[0].vif.unwrap() > 1e5 && (mlr_ni.terms[0].vif.unwrap() - vif_i).abs() / vif_i < 1e-6);

    let glm_oracles = load_glm_nb_oracles();
    let t3_case = glm_oracles.case("glm_linear_type_iii_dose_age").unwrap();
    let y14: Vec<Cell> = t3_case.input_f64_vec(&glm_oracles.file, "y").unwrap().into_iter().map(Cell::number).collect();
    let d14: Vec<Cell> = t3_case.input_str_vec(&glm_oracles.file, "dose").unwrap().into_iter().map(Cell::text).collect();
    let a14: Vec<Cell> = t3_case.input_f64_vec(&glm_oracles.file, "age").unwrap().into_iter().map(Cell::number).collect();
    let r_t3 = run_kind(
        &mv_cells_sheet("t3", &[("Y", None, &y14), ("Dose", Some(VariableRole::Categorical), &d14), ("Age", None, &a14)]),
        glm_kind(GlmFamily::Linear, 0, vec![1, 2], vec![(1, "Low".into())], true),
    )
    .unwrap();
    let t3 = tab_by_id(&r_t3, "glm-linear-type-iii");
    assert_eq!(t3.row_labels, vec!["Dose", "Age"]);
    glm_oracles.assert_case(
        "glm_linear_type_iii_dose_age",
        &[
            ("dose_ss", cell_num(&t3.rows[0][0]).into()),
            ("dose_df", cell_num(&t3.rows[0][1]).into()),
            ("dose_ms", cell_num(&t3.rows[0][2]).into()),
            ("dose_f", cell_num(&t3.rows[0][3]).into()),
            ("dose_p", cell_p(&t3.rows[0][4]).into()),
            ("age_ss", cell_num(&t3.rows[1][0]).into()),
            ("age_df", cell_num(&t3.rows[1][1]).into()),
            ("age_f", cell_num(&t3.rows[1][3]).into()),
            ("age_p", cell_p(&t3.rows[1][4]).into()),
        ],
    );

    let w_names: Vec<String> = (0..6).map(|j| format!("B{j}")).collect();
    for scale in [1.0_f64, 1.0 + f64::EPSILON, 3.0, 1.0e-12] {
        let mut des = Vec::with_capacity(21 * 6);
        let (mut yw1, mut yw2) = (Vec::with_capacity(21), Vec::with_capacity(21));
        for i in 0..=20 {
            let x = (i as f64) * scale;
            let row = [1.0, x, x.powi(2), x.powi(3), x.powi(4), x.powi(5)];
            des.extend_from_slice(&row);
            yw1.push(row.iter().sum());
            yw2.push(1.0 + 0.1 * x + 0.01 * x.powi(2) + 0.001 * x.powi(3) + 0.0001 * x.powi(4) + 0.00001 * x.powi(5));
        }
        let xm = DenseMatrix::from_row_major(21, 6, des).unwrap();
        for y in [&yw1, &yw2] {
            let r = multiple_linear_regression(&xm, y, &w_names, true, true, conf).unwrap();
            assert_close(r.durbin_watson, 2.0, 1e-12, "Wampler DW == 2");
            for (&yi, (&yh, &ri)) in y.iter().zip(r.fitted.iter().zip(r.residuals.iter())) {
                assert!(ri.abs() <= 1e-8 * yi.abs().max(1.0) && (yh + ri - yi).abs() <= 1e-9 * yi.abs().max(1.0));
            }
        }
    }
}
#[test]
fn audit_84_85_101_103_logistic_poisson_and_singular_fisher() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Scale-invariant logistic separation (#84).
    let ys40 = [
        0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0,
        1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
    ];
    let mut ref_pair = None;
    for scale in [100.0_f64, 1.0, 0.25, 0.1] {
        let xs: Vec<f64> = (1..=40).map(|i| (i as f64 / 40.0) * scale).collect();
        let fit = multiple_logistic_regression(
            &DenseMatrix::from_row_major(40, 2, xs.iter().flat_map(|&x| [1.0, x]).collect()).unwrap(),
            &ys40,
            &["Int".into(), "X".into()],
            false,
            conf,
        )
        .unwrap();
        assert!(fit.converged && !fit.separation_detected);
        let cur = (fit.terms[1].beta * scale, fit.deviance_residual);
        if let Some((rb, rd)) = ref_pair {
            assert_close(cur.0, rb, 1e-8, "logistic scale slope");
            assert_close(cur.1, rd, 1e-8, "logistic scale dev");
        } else {
            ref_pair = Some(cur);
        }
    }
    let xs_sep: Vec<f64> = (1..=10).map(|i| (i as f64) * 100.0).collect();
    let ys_sep: Vec<f64> = xs_sep.iter().map(|&x| if x > 500.0 { 1.0 } else { 0.0 }).collect();
    let r_sep = run_kind(&mv_num_sheet("sep", &[("Y", &ys_sep), ("X", &xs_sep)]), glm_kind(GlmFamily::Logistic, 0, vec![1], vec![], false)).unwrap();
    assert_eq!(scalar_opt(&r_sep, "Converged", None), Some(0.0));
    assert!(r_sep.checklist.iter().any(|c| c.assumption == "Logistic separation & calibration" && c.status == ChecklistStatus::Warn));

    // 2. Hosmer-Lemeshow ties & < 3 groups unavailable (#85).
    let mut y_f = vec![1.0; 5];
    y_f.extend(vec![0.0; 15]);
    y_f.extend(vec![1.0; 15]);
    y_f.extend(vec![0.0; 5]);
    let mut x_f = vec![0.0; 20];
    x_f.extend(vec![1.0; 20]);
    let r_hl = run_kind(&mv_num_sheet("hl", &[("Y", &y_f), ("X", &x_f)]), glm_kind(GlmFamily::Logistic, 0, vec![1], vec![], false)).unwrap();
    assert!(scalar_opt(&r_hl, "Hosmer-Lemeshow chi2", None).is_none());
    let mut rows4 = Vec::new();
    for xl in [0.0, 1.0, 2.0, 3.0] {
        for k in 0..10 {
            rows4.push((if (k as f64) < 2.0 + 2.0 * xl { 1.0 } else { 0.0 }, xl));
        }
    }
    let mut rows4_rev = rows4.clone();
    rows4_rev.reverse();
    let fit_a = multiple_logistic_regression(
        &DenseMatrix::from_row_major(40, 2, rows4.iter().flat_map(|&(_, x)| [1.0, x]).collect()).unwrap(),
        &rows4.iter().map(|&(y, _)| y).collect::<Vec<_>>(),
        &["I".into(), "L".into()],
        false,
        conf,
    )
    .unwrap();
    let fit_b = multiple_logistic_regression(
        &DenseMatrix::from_row_major(40, 2, rows4_rev.iter().flat_map(|&(_, x)| [1.0, x]).collect()).unwrap(),
        &rows4_rev.iter().map(|&(y, _)| y).collect::<Vec<_>>(),
        &["I".into(), "L".into()],
        false,
        conf,
    )
    .unwrap();
    assert_close(fit_a.hosmer_lemeshow_df, 2.0, 1e-12, "HL df=2");
    assert_close(fit_a.hosmer_lemeshow_chi2, fit_b.hosmer_lemeshow_chi2, 1e-12, "HL row-order inv");

    // 3. Poisson unclamped 1e11 counts (#101), non-integer rejection (#103), & singular Fisher info (RV-26).
    let mut r = 2.0_f64;
    for _ in 0..30 {
        r -= (0.74 * r.powi(3) - 0.26 * r.powi(2) - 1.26 * r - 2.26) / (2.22 * r.powi(2) - 0.52 * r - 1.26);
    }
    let p_lg = multiple_poisson_regression(
        &DenseMatrix::from_row_major(4, 2, vec![1.0, 0.0, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0]).unwrap(),
        &[1e11, 2.1e11, 3.9e11, 8e11],
        &["I".into(), "x".into()],
        false,
        conf,
    )
    .unwrap();
    assert!(p_lg.converged && p_lg.terms[0].beta > 25.0);
    assert_close(p_lg.terms[1].beta, r.ln(), 1e-8, "Poisson 1e11 b1");
    assert_close(p_lg.terms[0].beta, (1.5e12_f64 / (1.0 + r + r.powi(2) + r.powi(3))).ln(), 1e-8, "Poisson 1e11 b0");
    assert!(matches!(
        run_kind(
            &mv_num_sheet("pf", &[("R", &[1.0, 2.5, 4.0, 6.0, 9.0]), ("X", &[0.0, 1.0, 2.0, 3.0, 4.0])]),
            glm_kind(GlmFamily::Poisson, 0, vec![1], vec![], false)
        ),
        Err(StatsError::InvalidParameter { name: "poisson_y", .. })
    ));

    let x10 = [0.2, 0.5, 0.9, 1.3, 1.8, 2.2, 2.7, 3.1, 3.6, 4.0];
    let xm_col = DenseMatrix::from_row_major(10, 3, x10.iter().flat_map(|&v| [1.0, v, 2.0 * v + 1.0]).collect()).unwrap();
    let yb = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let yc = [2.0, 3.0, 5.0, 4.0, 8.0, 11.0, 14.0, 19.0, 23.0, 30.0];
    assert!(matches!(
        multiple_logistic_regression(&xm_col, &yb, &["I".into(), "x1".into(), "x2".into()], true, conf),
        Err(StatsError::Math(MathError::SingularMatrix { rank: 2, expected_rank: 3 }))
    ));
    assert!(matches!(
        multiple_poisson_regression(&xm_col, &yc, &["I".into(), "x1".into(), "x2".into()], true, conf),
        Err(StatsError::Math(MathError::SingularMatrix { rank: 2, expected_rank: 3 }))
    ));
    // W4-1: Completely separated logistic regression applies ridge regularization in standardized
    // predictor coordinates so slopes (beta_1 * scale), z-statistics, P values, and deviance are
    // strictly invariant to predictor unit rescaling (1e4 vs 1.0 vs 1e-6).
    let y_sep8 = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let fit_sep_unit = multiple_logistic_regression(
        &DenseMatrix::from_row_major(8, 2, [-1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 1.0].iter().flat_map(|&v| [1.0, v]).collect()).unwrap(),
        &y_sep8,
        &["I".into(), "x".into()],
        false,
        conf,
    )
    .unwrap();
    assert!(!fit_sep_unit.converged);
    assert!(fit_sep_unit.terms.iter().all(|t| t.se.is_nan() && t.z_statistic.is_nan() && t.p_value.is_nan()));
    for sc in [1e4_f64, 1e-6_f64] {
        let x_sc = DenseMatrix::from_row_major(8, 2, [-sc, -sc, -sc, -sc, sc, sc, sc, sc].iter().flat_map(|&v| [1.0, v]).collect()).unwrap();
        let fit_sc = multiple_logistic_regression(&x_sc, &y_sep8, &["I".into(), "x".into()], false, conf).unwrap();
        assert!(!fit_sc.converged);
        assert_close(fit_sc.terms[1].beta * sc, fit_sep_unit.terms[1].beta, 1e-10, "W4-1 unit-invariant slope");
        assert!(fit_sc.terms[1].se.is_nan() && fit_sc.terms[1].z_statistic.is_nan() && fit_sc.terms[1].p_value.is_nan());
        assert_close(fit_sc.deviance_residual, fit_sep_unit.deviance_residual, 1e-10, "W4-1 unit-invariant deviance");
    }
    // CB-1585: Zero-count boundary separation on a full-rank design matrix returns a non-converged
    // fit with unavailable (NaN) SEs/P values instead of aborting with SingularMatrix.
    let x_psep =
        DenseMatrix::from_row_major(10, 2, [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0].iter().flat_map(|&g| [1.0, g]).collect()).unwrap();
    let psep_fit = multiple_poisson_regression(&x_psep, &[6.0, 8.0, 5.0, 7.0, 9.0, 0.0, 0.0, 0.0, 0.0, 0.0], &["I".into(), "g".into()], false, conf)
        .expect("zero-count boundary separation must return non-converged fit rather than SingularMatrix");
    assert!(!psep_fit.converged);
    assert!(psep_fit.terms.iter().all(|t| t.se.is_nan() && t.p_value.is_nan()));
    assert!(matches!(
        run_kind(&mv_num_sheet("sgl", &[("Y", &yb), ("X1", &x10), ("X2", &x10)]), glm_kind(GlmFamily::Logistic, 0, vec![1, 2], vec![], true)),
        Err(StatsError::Math(MathError::SingularMatrix { .. }))
    ));
}
#[test]
fn audit_102_117_passing_bablok_cusum_rows_replicates_vertical_and_alpha() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. CUSUM exact Passing & Bablok (1983, §3.3) H / sqrt(L + l) normalization & Type I error control (#102, AUD-05-03).
    let mut rng = DeterministicRng::from_seed(0x102_BABC);
    for (n, trials) in [(30_usize, 400_usize), (100_usize, 250_usize)] {
        let mut rej = 0_usize;
        for _ in 0..trials {
            let (mut xs, mut ys) = (Vec::with_capacity(n), Vec::with_capacity(n));
            for _ in 0..n {
                let x = 1.0 + 9.0 * rng.next_open_f64();
                xs.push(x + 0.25 * rng.standard_normal());
                ys.push(1.5 + 1.2 * x + 0.25 * rng.standard_normal());
            }
            let pb = passing_bablok_regression(&xs, &ys, conf).unwrap();
            let scale_y = ys.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            let scale_x = xs.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            let tol = 1e-12 * (1.0 + scale_y + (pb.slope * scale_x).abs());
            let l_plus_l = pb.residuals.iter().filter(|&&r| r.abs() > tol).count();
            assert_close(pb.cusum_statistic, pb.cusum_h / (l_plus_l as f64).sqrt(), 1e-12, "PB CUSUM H/sqrt(L+l)");
            if pb.cusum_p_value < 0.05 {
                rej += 1;
            }
        }
        let rate = rej as f64 / trials as f64;
        assert!(rate <= 0.05, "PB CUSUM n={n} Type I error rate={rate:.3} exceeded nominal 0.05");
    }

    // 2. Source row indices across Column, MV, and XY (#117) + XY RawReplicates & overflow sanitization (FA-SEC06-07).
    let (xs, ys) = ([1.0, 2.0, 3.0, 4.0, 5.0, 6.0], [2.1, 4.0, 6.2, 7.9, 10.1, 12.0]);
    let xc: Vec<Cell> = xs.iter().enumerate().map(|(r, &x)| if r == 4 { Cell::excluded_number(x) } else { Cell::number(x) }).collect();
    let yc: Vec<Cell> = ys.iter().enumerate().map(|(r, &y)| if r == 1 { Cell::empty() } else { Cell::number(y) }).collect();
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 6).unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for r in 0..6 {
        col.data_sets[0].cells[r][0] = xc[r].clone();
        col.data_sets[1].cells[r][0] = yc[r].clone();
        xy.set_x_cell(r, xc[r].clone()).unwrap();
        xy.data_sets[0].cells[r][0] = yc[r].clone();
    }
    let pb_k = AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 });
    for sh in [
        DataSheet::new("pbc", "PBC", TableArchetype::Column(col)).unwrap(),
        mv_cells_sheet("pbm", &[("X", None, &xc), ("Y", None, &yc)]),
        DataSheet::new("pbx", "PBX", TableArchetype::Xy(xy)).unwrap(),
    ] {
        assert_eq!(tab_by_id(&run_kind(&sh, pb_k.clone()).unwrap(), "pb-residuals").row_labels, vec!["Row 1", "Row 3", "Row 4", "Row 6"]);
    }

    let mut xy_rep = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 5).unwrap();
    let (mut fx, mut fy) = (Vec::new(), Vec::new());
    for r in 0..5 {
        let xv = (r + 1) as f64;
        xy_rep.set_x_cell(r, Cell::number(xv)).unwrap();
        for (s, yv) in [xv + 0.1, 1.5 * xv + 0.2, 2.0 * xv - 0.1].into_iter().enumerate() {
            xy_rep.data_sets[0].cells[r][s] = Cell::number(yv);
            fx.push(xv);
            fy.push(yv);
        }
    }
    let r_rep = run_kind(&DataSheet::new("pbr", "PBR", TableArchetype::Xy(xy_rep)).unwrap(), pb_k.clone()).unwrap();
    let r_flt = run_kind(&xy_sheet("pbf", &fx, &fy), pb_k.clone()).unwrap();
    assert_eq!((scalar(&r_rep, "N"), scalar(&r_rep, "Slope")), (15.0, scalar(&r_flt, "Slope")));
    assert!(matches!(
        run_kind(&xy_sheet("pbb", &[0.0, 1.0, 2.0, 3.0, 1e307], &[0.0, 1e10, 2e10, 3e10, 1e307]), pb_k),
        Err(StatsError::Math(MathError::DomainError { name: "non_finite_curve_point", .. }))
    ));

    // 3. Vertical slopes +inf included in N (order-invariant K; AUD-05-34) + X<->Y equivariance (RV-34) + linearity alpha (FA-SEC06-11).
    let pb_v = passing_bablok_regression(&[1.0, 2.0, 2.0, 4.0, 6.0], &[2.0, 5.0, 20.0, 8.0, 11.0], conf).unwrap();
    let pb_s = passing_bablok_regression(&[1.0, 2.0, 2.0, 4.0, 6.0], &[2.0, 20.0, 5.0, 8.0, 11.0], conf).unwrap();
    assert_eq!((pb_v.valid_slopes, pb_v.k_offset, pb_s.valid_slopes, pb_s.k_offset), (10, 2, 10, 2));
    assert_close(pb_v.slope, 2.5, 1e-12, "PB vertical slope");
    assert_close(pb_s.slope, pb_v.slope, 1e-12, "PB swap slope");
    assert_eq!(passing_bablok_regression(&[1.0, 2.0, 2.0, 4.0, 6.0], &[2.0, 5.0, 5.0, 8.0, 11.0], conf).unwrap().valid_slopes, 9);
    let (hx, hy) = ([1.0, 2.0, 3.0, 4.5, 6.0, 8.0, 10.0], [3.0, 5.2, 5.2, 10.1, 13.0, 17.4, 21.0]);
    let (pxy, pyx) = (passing_bablok_regression(&hx, &hy, conf).unwrap(), passing_bablok_regression(&hy, &hx, conf).unwrap());
    assert_close(pyx.slope, 1.0 / pxy.slope, 1e-12, "PB X<->Y slope");
    assert_close(pyx.intercept, -pxy.intercept / pxy.slope, 1e-11, "PB X<->Y intercept");
    let xs36: Vec<f64> = (1..=36).map(f64::from).collect();
    let ys36: Vec<f64> = xs36.iter().map(|&x| 0.25 * x * x + 0.5 * x + 1.0).collect();
    assert!(!passing_bablok_regression(&xs36, &ys36, conf).unwrap().linearity_passed);
    assert!(passing_bablok_regression(&xs36, &ys36, ConfidenceLevel::PERCENT_99).unwrap().linearity_passed);
}
#[test]
fn audit_aud05_regression_glm_and_passing_bablok_edge_oracles() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // AUD-05-03 (Passing-Bablok CUSUM sheet label) & AUD-05-34 (k_offset=0 tied-X swap invariance).
    let pb_sh = xy_sheet("pb-lbl", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[1.5, 2.1, 3.9, 4.5, 6.3, 6.9]);
    let pb_rs = run_kind(&pb_sh, AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).unwrap();
    assert!(tab_by_id(&pb_rs, "pb-summary").row_labels.iter().any(|l| l == "CUSUM standardized H / sqrt(L + l)"));
    let (pb1, pb2) = (
        passing_bablok_regression(&[1.0, 2.0, 2.0, 3.0, 4.0], &[1.0, 1.0, 3.0, 3.0, 4.0], conf).unwrap(),
        passing_bablok_regression(&[1.0, 2.0, 2.0, 3.0, 4.0], &[1.0, 3.0, 1.0, 3.0, 4.0], conf).unwrap(),
    );
    assert_eq!((pb1.k_offset, pb2.k_offset, pb1.valid_slopes), (0, 0, pb2.valid_slopes));
    assert_close(pb1.slope, pb2.slope, 1e-12, "PB tied-X swap slope");

    // AUD-05-10 (Durbin & Watson 1950): Tiny-scale MLR adj R^2 & exact DW = 0.0 on constant nonzero no-intercept residuals.
    let y_u = [1.2, 1.8, 3.5, 3.1, 5.4, 5.1, 7.6, 7.2, 9.5, 9.1];
    let y_t: Vec<f64> = y_u.iter().map(|&v| v * 1e-16).collect();
    let x10 = DenseMatrix::from_row_major(10, 2, (1..=10).flat_map(|i| [1.0, i as f64]).collect()).unwrap();
    let nm2 = ["Intercept".into(), "X".into()];
    let (ru, rt) = (
        multiple_linear_regression(&x10, &y_u, &nm2, true, false, conf).unwrap(),
        multiple_linear_regression(&x10, &y_t, &nm2, true, false, conf).unwrap(),
    );
    assert_close(rt.r_squared, ru.r_squared, 1e-12, "tiny y R^2");
    assert_close(rt.adjusted_r_squared, ru.adjusted_r_squared, 1e-12, "tiny y adj R^2");
    let dw0 = multiple_linear_regression(
        &DenseMatrix::from_row_major(4, 1, vec![1.0, -1.0, 1.0, -1.0]).unwrap(),
        &[1.0; 4],
        &["X".into()],
        false,
        false,
        conf,
    )
    .unwrap();
    assert_close(dw0.durbin_watson, 0.0, 1e-12, "exact DW = 0.0");

    // AUD-05-28 & AUD-05-32: Rare-event logistic convergence & shifted-predictor (1e6) invariance for Logistic & Poisson.
    let n_rare = 60_000_usize;
    let x_rare: Vec<f64> = (0..n_rare).flat_map(|i| [1.0, (i % 20) as f64 - 9.5]).collect();
    let mut y_rare = vec![0.0_f64; n_rare];
    for idx in [5, 10_008, 20_012, 30_014, 40_016] {
        y_rare[idx] = 1.0;
    }
    let rare = multiple_logistic_regression(&DenseMatrix::from_row_major(n_rare, 2, x_rare).unwrap(), &y_rare, &nm2, false, conf).unwrap();
    assert!(rare.converged && !rare.separation_detected);

    let y_bin = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let y_cnt = [1.0, 2.0, 2.0, 3.0, 5.0, 4.0, 7.0, 9.0, 11.0, 15.0, 20.0];
    let m0 = DenseMatrix::from_row_major(11, 2, (0..=10).flat_map(|i| [1.0, i as f64]).collect()).unwrap();
    let ms = DenseMatrix::from_row_major(11, 2, (0..=10).flat_map(|i| [1.0, i as f64 + 1_000_000.0]).collect()).unwrap();
    let (l0, ls) = (
        multiple_logistic_regression(&m0, &y_bin, &nm2, false, conf).unwrap(),
        multiple_logistic_regression(&ms, &y_bin, &nm2, false, conf).unwrap(),
    );
    assert!(ls.converged);
    assert_close(ls.terms[1].beta, l0.terms[1].beta, 1e-7, "shifted logistic beta1");
    assert_close(ls.terms[1].se, l0.terms[1].se, 1e-7, "shifted logistic se1");
    let (p0, ps) =
        (multiple_poisson_regression(&m0, &y_cnt, &nm2, false, conf).unwrap(), multiple_poisson_regression(&ms, &y_cnt, &nm2, false, conf).unwrap());
    assert!(ps.converged);
    assert_close(ps.terms[1].beta, p0.terms[1].beta, 1e-7, "shifted poisson beta1");
    assert_close(ps.terms[1].se, p0.terms[1].se, 1e-7, "shifted poisson se1");

    // AUD-13-06 (Logistic GLM): Emits an "ROC" FittedCurveOverlay whose trapezoidal AUC matches DeLong ROC AUC.
    let xs_roc = [-4.0, -3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    let ys_roc = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let glm_res =
        run_kind(&mv_num_sheet("mv-glm", &[("Outcome", &ys_roc), ("Dose", &xs_roc)]), glm_kind(GlmFamily::Logistic, 0, vec![1], vec![], false))
            .unwrap();
    let mut pts: Vec<(f64, f64)> = glm_res.fitted_curves.iter().find(|c| c.equation_id == "ROC").unwrap().points.iter().map(|p| (p.x, p.y)).collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let trap_auc: f64 = pts.windows(2).map(|w| 0.5 * (w[1].0 - w[0].0) * (w[0].1 + w[1].1)).sum();
    assert_close(trap_auc, scalar(&glm_res, "ROC AUC"), 1e-10, "Logistic GLM ROC overlay AUC");
}
fn design_matrix(cols: &[&[f64]]) -> DenseMatrix {
    let n = cols[0].len();
    let p = cols.len() + 1;
    let mut raw = Vec::with_capacity(n * p);
    for i in 0..n {
        raw.push(1.0);
        for col in cols {
            raw.push(col[i]);
        }
    }
    DenseMatrix::from_row_major(n, p, raw).unwrap()
}
fn wf_glm_kind(family: GlmFamily, compute_vif: bool, predictors: Vec<usize>) -> AnalysisKind {
    AnalysisKind::GeneralizedLinearModel(GlmSpec {
        family,
        response_column: 0,
        predictor_columns: predictors,
        reference_levels: Vec::new(),
        compute_vif,
        ..Default::default()
    })
}
#[test]
fn wf40_linear_glm_aic_type_iii_covariance_residuals_and_normality_checklist() {
    let x1 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let x2 = [2.0, 1.5, 4.0, 3.5, 6.0, 5.0, 8.5, 7.5, 9.0, 11.0];
    let y = [3.1, 4.0, 6.8, 7.2, 10.1, 10.4, 13.8, 14.1, 16.5, 19.2];
    let sheet = mv_num_sheet("mv-lin", &[("Y", &y), ("X1", &x1), ("X2", &x2)]);
    let res = run_kind(&sheet, wf_glm_kind(GlmFamily::Linear, true, vec![1, 2])).unwrap();
    assert_diagnostics_only(&res, "Linear GLM normal");

    let terms = vec![String::from("Intercept"), String::from("X1"), String::from("X2")];
    let oracle = multiple_linear_regression(&design_matrix(&[&x1, &x2]), &y, &terms, true, true, ConfidenceLevel::default()).unwrap();
    assert_approx(scalar_value(&res, "AIC", None), oracle.aic, 1e-12, "Linear AIC");
    assert_eq!(tab_by_id(&res, "glm-linear-anova").rows.len(), 3);

    let t3_tab = tab_by_id(&res, "glm-linear-type-iii");
    assert_eq!(t3_tab.kind, ResultTabKind::AnovaTable);
    assert_eq!(t3_tab.row_labels, vec!["X1", "X2"]);
    assert_eq!(t3_tab.column_headers, vec!["SS", "df", "MS", "F", "P value"]);
    for (idx, term) in oracle.terms[1..].iter().enumerate() {
        let ss = term.type_iii_ss.unwrap();
        assert_approx(cell_num(&t3_tab.rows[idx][0]), ss, 1e-12, "Type III SS");
        assert_approx(cell_num(&t3_tab.rows[idx][1]), 1.0, 1e-12, "Type III df");
        assert_approx(cell_num(&t3_tab.rows[idx][2]), ss, 1e-12, "Type III MS");
        assert_approx(cell_num(&t3_tab.rows[idx][3]), term.type_iii_f.unwrap(), 1e-12, "Type III F");
        assert_approx(cell_p_val(&t3_tab.rows[idx][4]), term.type_iii_p.unwrap(), 1e-12, "Type III P");
    }

    let cov_tab = tab_by_id(&res, "glm-linear-covariance");
    assert_eq!((cov_tab.kind, &cov_tab.column_headers, &cov_tab.row_labels), (ResultTabKind::CovarianceMatrix, &terms, &terms));
    for j in 0..3 {
        assert_approx(cell_num(&cov_tab.rows[j][j]).sqrt(), oracle.terms[j].se, 1e-10, "sqrt(Cov diag) == SE");
        for k in 0..3 {
            assert_approx(cell_num(&cov_tab.rows[j][k]), oracle.cov_beta[j][k], 1e-12, "Cov entry matches oracle");
        }
    }

    let resid_tab = tab_by_id(&res, "glm-linear-residuals");
    assert_eq!(resid_tab.kind, ResultTabKind::Residuals);
    assert_eq!(resid_tab.column_headers, vec!["Observed Y", "Predicted Y", "Residual", "Leverage", "Cook's D", "X", "Weight", "Weighted Residual"]);
    assert_eq!(resid_tab.rows.len(), 10);
    let mut lev_sum = 0.0;
    for (i, &yi) in y.iter().enumerate() {
        let (obs, pred, r_val, lev, cook) = (
            cell_num(&resid_tab.rows[i][0]),
            cell_num(&resid_tab.rows[i][1]),
            cell_num(&resid_tab.rows[i][2]),
            cell_num(&resid_tab.rows[i][3]),
            cell_num(&resid_tab.rows[i][4]),
        );
        assert_approx(obs, yi, 1e-12, "Observed Y");
        assert_approx(pred, oracle.fitted[i], 1e-12, "Predicted Y");
        assert_approx(r_val, obs - pred, 1e-12, "Residual == Observed - Predicted");
        assert_approx(lev, oracle.leverage[i], 1e-12, "Leverage");
        assert_approx(cook, oracle.cooks_distance[i], 1e-12, "Cook's D");
        assert!(cook >= 0.0);
        lev_sum += lev;
    }
    assert_approx(lev_sum, 3.0, 1e-10, "Sum of leverages == rank");
    assert!(res.checklist.iter().find(|c| c.assumption == "Residual normality").unwrap().remediation.is_none());

    let sx: Vec<f64> = (0..12).map(f64::from).collect();
    let sy: Vec<f64> = (0..12).map(|r| if r == 11 { 500.0 } else { (r as f64) * 2.0 }).collect();
    let skew_res = run_kind(&mv_num_sheet("mv-skew", &[("Y", &sy), ("X", &sx)]), wf_glm_kind(GlmFamily::Linear, false, vec![1])).unwrap();
    assert_diagnostics_only(&skew_res, "Linear GLM skewed");
    let skew_item = skew_res.checklist.iter().find(|c| c.assumption == "Residual normality").unwrap();
    assert_eq!((skew_item.status, &skew_item.remediation), (ChecklistStatus::Warn, &None));
}
#[test]
fn wf41_logistic_glm_vif_aic_hosmer_classification_sweep_and_predictions() {
    let dose = [1.0, 1.5, 2.0, 2.5, 3.0, 3.2, 4.0, 4.5, 5.0, 5.5, 6.0, 6.5, 7.0, 7.5];
    let bio = [2.1, 1.9, 3.0, 2.8, 3.5, 4.2, 4.1, 5.2, 5.4, 6.1, 5.9, 7.0, 7.1, 8.0];
    let y = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let sheet = mv_num_sheet("mv-log", &[("Outcome", &y), ("Dose", &dose), ("Biomarker", &bio)]);

    let res_novif = run_kind(&sheet, wf_glm_kind(GlmFamily::Logistic, false, vec![1, 2])).unwrap();
    assert_eq!(tab_by_id(&res_novif, "glm-logistic-params").column_headers.len(), 6);

    let res = run_kind(&sheet, wf_glm_kind(GlmFamily::Logistic, true, vec![1, 2])).unwrap();
    assert_diagnostics_only(&res, "Logistic GLM");
    let params_tab = tab_by_id(&res, "glm-logistic-params");
    assert_eq!((params_tab.column_headers.len(), params_tab.column_headers[6].as_str(), &params_tab.rows[0][6]), (7, "VIF", &ResultCell::Empty));
    assert!(cell_num(&params_tab.rows[1][6]) > 1.0 && cell_num(&params_tab.rows[2][6]) > 1.0);

    let terms = vec![String::from("Intercept"), String::from("Dose"), String::from("Biomarker")];
    let oracle = multiple_logistic_regression(&design_matrix(&[&dose, &bio]), &y, &terms, true, ConfidenceLevel::default()).unwrap();
    assert_approx(scalar_value(&res, "AIC", None), oracle.aic, 1e-12, "Logistic AIC");
    assert_approx(scalar_value(&res, "Hosmer-Lemeshow chi2", None), oracle.hosmer_lemeshow_chi2, 1e-12, "HL chi2");
    assert_approx(scalar_value(&res, "Hosmer-Lemeshow P", None), oracle.hosmer_lemeshow_p, 1e-12, "HL P");

    let cls_tab = tab_by_id(&res, "glm-logistic-classification");
    assert_eq!(cls_tab.kind, ResultTabKind::Diagnostics);
    assert_eq!(cls_tab.column_headers, vec!["Cutoff", "TP", "FP", "FN", "TN", "Sensitivity", "Specificity", "PPV", "NPV", "Accuracy"]);
    assert_eq!(cls_tab.rows.len(), 10);
    assert_approx(cell_num(&cls_tab.rows[0][0]), 0.5, 1e-12, "Primary cutoff 0.5");
    let (tp, fp, fn_cnt, tn) =
        (cell_num(&cls_tab.rows[0][1]), cell_num(&cls_tab.rows[0][2]), cell_num(&cls_tab.rows[0][3]), cell_num(&cls_tab.rows[0][4]));
    assert_approx(tp + fp + fn_cnt + tn, 14.0, 1e-12, "Confusion counts sum to N");
    assert_approx(cell_num(&cls_tab.rows[0][5]), tp / (tp + fn_cnt), 1e-12, "Sensitivity");
    assert_approx(cell_num(&cls_tab.rows[0][6]), tn / (tn + fp), 1e-12, "Specificity");
    assert_approx(cell_num(&cls_tab.rows[0][7]), tp / (tp + fp), 1e-12, "PPV");
    assert_approx(cell_num(&cls_tab.rows[0][8]), tn / (tn + fn_cnt), 1e-12, "NPV");
    assert_approx(cell_num(&cls_tab.rows[0][9]), (tp + tn) / 14.0, 1e-12, "Accuracy");
    for (k, row) in cls_tab.rows.iter().enumerate().skip(1) {
        assert_approx(cell_num(&row[0]), (k as f64) * 0.1, 1e-12, "Sweep cutoff value");
        let sum_k: f64 = row[1..=4].iter().map(cell_num).sum();
        assert_approx(sum_k, 14.0, 1e-12, "Sweep confusion counts sum to N");
    }

    let pred_tab = tab_by_id(&res, "glm-logistic-predictions");
    assert_eq!(pred_tab.kind, ResultTabKind::Residuals);
    assert_eq!(pred_tab.column_headers, vec!["Observed Y", "Predicted probability", "Predicted class"]);
    assert_eq!(pred_tab.rows.len(), 14);
    for i in 0..14 {
        let p = cell_num(&pred_tab.rows[i][1]);
        assert!(p > 0.0 && p < 1.0);
        assert_approx(p, oracle.predicted_probs[i], 1e-12, "Predicted prob");
        assert_approx(cell_num(&pred_tab.rows[i][2]), if p >= 0.5 { 1.0 } else { 0.0 }, 1e-12, "Predicted class");
    }
}
#[test]
fn wf42_poisson_glm_vif_aic_mcfadden_and_residuals() {
    let x1 = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5];
    let x2 = [1.0, 1.2, 1.8, 2.0, 2.6, 2.9, 3.6, 4.0, 4.3, 5.1, 5.5, 6.2];
    let y = [1.0, 2.0, 2.0, 3.0, 4.0, 6.0, 8.0, 11.0, 15.0, 20.0, 26.0, 34.0];
    let sheet = mv_num_sheet("mv-pois", &[("Counts", &y), ("X1", &x1), ("X2", &x2)]);

    assert_eq!(
        tab_by_id(&run_kind(&sheet, wf_glm_kind(GlmFamily::Poisson, false, vec![1, 2])).unwrap(), "glm-poisson-params").column_headers.len(),
        6
    );

    let res = run_kind(&sheet, wf_glm_kind(GlmFamily::Poisson, true, vec![1, 2])).unwrap();
    assert_diagnostics_only(&res, "Poisson GLM");
    let params_tab = tab_by_id(&res, "glm-poisson-params");
    assert_eq!((params_tab.column_headers.len(), params_tab.column_headers[6].as_str(), &params_tab.rows[0][6]), (7, "VIF", &ResultCell::Empty));
    assert!(cell_num(&params_tab.rows[1][6]) > 1.0);

    let terms = vec![String::from("Intercept"), String::from("X1"), String::from("X2")];
    let oracle = multiple_poisson_regression(&design_matrix(&[&x1, &x2]), &y, &terms, true, ConfidenceLevel::default()).unwrap();
    assert_approx(scalar_value(&res, "AIC", None), oracle.aic, 1e-12, "Poisson AIC");
    let expected_mcfadden = (1.0 - oracle.log_lik_model / oracle.log_lik_null).clamp_or_lo(0.0, 1.0);
    assert!(expected_mcfadden > 0.0 && expected_mcfadden < 1.0);
    assert_approx(scalar_value(&res, "McFadden R squared", None), expected_mcfadden, 1e-12, "Poisson McFadden R^2");

    let resid_tab = tab_by_id(&res, "glm-poisson-residuals");
    assert_eq!(resid_tab.kind, ResultTabKind::Residuals);
    assert_eq!(resid_tab.column_headers, vec!["Observed Y", "Predicted count", "Pearson residual", "Deviance residual"]);
    assert_eq!(resid_tab.rows.len(), 12);
    let (mut sum_p2, mut sum_d2) = (0.0, 0.0);
    for (i, &yi) in y.iter().enumerate() {
        let (obs, mu, pearson, dev) =
            (cell_num(&resid_tab.rows[i][0]), cell_num(&resid_tab.rows[i][1]), cell_num(&resid_tab.rows[i][2]), cell_num(&resid_tab.rows[i][3]));
        assert_approx(obs, yi, 1e-12, "Poisson Obs Y");
        assert_approx(mu, oracle.predicted_means[i], 1e-12, "Poisson Pred mu");
        assert_approx(pearson, (obs - mu) / mu.sqrt(), 1e-12, "Pearson residual identity");
        sum_p2 += pearson * pearson;
        sum_d2 += dev * dev;
    }
    assert_approx(sum_p2, oracle.pearson_chi2, 1e-10, "Sum(Pearson^2) == Pearson chi2");
    assert_approx(sum_d2, oracle.deviance_residual, 1e-10, "Sum(Deviance^2) == Residual deviance");
}
#[test]
fn cb012_negbin_omnibus_lrt_fits_null_dispersion_freely() {
    use curvebook_doc::{GlmFamily, GlmSpec, ModelFormulaSpec};

    let oracles = load_glm_nb_legacy_oracles();
    let case_id = "negbin_omnibus_lrt_two_group";
    let case = oracles.case(case_id).unwrap();
    let g0 = case.input_f64_vec(&oracles.file, "g0").unwrap();
    let g1 = case.input_f64_vec(&oracles.file, "g1").unwrap();
    let mut y = Vec::with_capacity(g0.len() + g1.len());
    let mut x1 = Vec::with_capacity(g0.len() + g1.len());
    y.extend_from_slice(&g0);
    x1.extend(std::iter::repeat_n(0.0, g0.len()));
    y.extend_from_slice(&g1);
    x1.extend(std::iter::repeat_n(1.0, g1.len()));

    let x_mat = design_matrix(&[&x1]);
    let names = vec![String::from("Intercept"), String::from("Group")];
    let nb = multiple_negbin_regression(&x_mat, &y, &names, false, ConfidenceLevel::DEFAULT_95).unwrap();
    oracles.assert_case(case_id, &[("theta_null", nb.theta_null.into()), ("lr_chi2", nb.lr_chi2.into()), ("lr_p", nb.lr_p.into())]);

    // Sheet entry point matches and agrees with intercept-only nested LRT.
    let sheet = mv_num_sheet("cb012-nb", &[("Y", &y), ("Group", &x1)]);
    let rs = run_kind(
        &sheet,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::NegativeBinomial,
            response_column: 0,
            predictor_columns: vec![1],
            nested_comparison: Some(ModelFormulaSpec { include_intercept: true, terms: vec![] }),
            ..Default::default()
        }),
    )
    .unwrap();
    oracles.assert_case(
        case_id,
        &[
            ("theta_null", scalar_value(&rs, "Null dispersion (theta_0)", None).into()),
            ("lr_chi2", scalar_value(&rs, "LR chi-square", None).into()),
            ("lr_p", scalar_value(&rs, "LR P value", None).into()),
        ],
    );
    assert_approx(
        scalar_value(&rs, "Nested LRT chi2", None),
        scalar_value(&rs, "LR chi-square", None),
        1e-10,
        "NB2 omnibus == intercept-only nested LRT",
    );
    assert!(rs.scalars.iter().any(|s| s.key == "Conditional null deviance (at full theta)"));
}

#[test]
fn d1_oracle_negbin_diagnostics_and_profile_ci_match_r_4_6_1() {
    let oracles = load_glm_nb_oracles();
    let case_id = "negbin_diagnostics_and_profile_ci_two_group";
    let case = oracles.case(case_id).unwrap();
    let y = case.input_f64_vec(&oracles.file, "y").unwrap();
    let group = case.input_f64_vec(&oracles.file, "group").unwrap();

    let x_mat = design_matrix(&[&group]);
    let names = vec![String::from("Intercept"), String::from("Group")];
    let nb = multiple_negbin_regression(&x_mat, &y, &names, false, ConfidenceLevel::DEFAULT_95).unwrap();
    let beta: Vec<f64> = nb.terms.iter().map(|t| t.beta).collect();
    let se: Vec<f64> = nb.terms.iter().map(|t| t.se).collect();

    let profile_cis = profile_ci_negbin(&x_mat, &y, &beta, &se, nb.theta, nb.log_lik_model, ConfidenceLevel::DEFAULT_95).unwrap();
    let profile_ci_lo: Vec<f64> = profile_cis.iter().map(|&(lo, _)| lo).collect();
    let profile_ci_hi: Vec<f64> = profile_cis.iter().map(|&(_, hi)| hi).collect();

    // Canonical Fisher information inverse (X^T W X)^{-1} with NB2 weights w_i = theta * mu_i / (theta + mu_i).
    let p = x_mat.ncols();
    let mut xtwx = vec![0.0_f64; p * p];
    for (r, &mu) in nb.predicted_means.iter().enumerate() {
        let w = (nb.theta * mu) / (nb.theta + mu);
        for j in 0..p {
            let xrj = x_mat.get(r, j).unwrap();
            for k in 0..p {
                xtwx[j * p + k] += w * xrj * x_mat.get(r, k).unwrap();
            }
        }
    }
    let chol = curvebook_math::linalg::cholesky(&DenseMatrix::from_row_major(p, p, xtwx).unwrap()).unwrap();
    let mut cov_raw = vec![0.0_f64; p * p];
    for j in 0..p {
        let mut ej = vec![0.0_f64; p];
        ej[j] = 1.0;
        let col = chol.solve(&ej).unwrap();
        for i in 0..p {
            cov_raw[i * p + j] = col[i];
        }
    }
    let cov_canonical = DenseMatrix::from_row_major(p, p, cov_raw).unwrap();
    let diag = compute_negbin_diagnostics(&x_mat, &y, &nb.predicted_means, &cov_canonical, nb.theta).unwrap();

    oracles.assert_case(
        case_id,
        &[
            ("beta", beta.into()),
            ("theta", nb.theta.into()),
            ("profile_ci_lo", profile_ci_lo.into()),
            ("profile_ci_hi", profile_ci_hi.into()),
            ("leverage", diag.leverage.into()),
            ("pearson_residuals", diag.pearson_residuals.into()),
            ("deviance_residuals", diag.deviance_residuals.into()),
            ("cooks_distance", diag.cooks_distance.into()),
            ("dfbetas", diag.dfbetas.into()),
        ],
    );
}

#[test]
fn passing_bablok_rejects_over_budget_sample_size_before_allocation() {
    assert_eq!(PASSING_BABLOK_MAX_SLOPE_BYTES, 32 * 1024 * 1024);
    assert_eq!(PASSING_BABLOK_MAX_PAIRS, PASSING_BABLOK_MAX_SLOPE_BYTES / std::mem::size_of::<f64>());
    const {
        assert!(PASSING_BABLOK_MAX_N * (PASSING_BABLOK_MAX_N - 1) / 2 <= PASSING_BABLOK_MAX_PAIRS);
        assert!((PASSING_BABLOK_MAX_N + 1) * PASSING_BABLOK_MAX_N / 2 > PASSING_BABLOK_MAX_PAIRS);
    }
    assert_eq!(PASSING_BABLOK_CANCEL_CHECK_INTERVAL, 4_096);

    let over_n = PASSING_BABLOK_MAX_N + 1;
    let xs: Vec<f64> = (0..over_n).map(|i| i as f64).collect();
    let ys: Vec<f64> = (0..over_n).map(|i| 1.5 + 1.1 * (i as f64)).collect();

    let err = passing_bablok_regression(&xs, &ys, ConfidenceLevel::DEFAULT_95).unwrap_err();
    assert_eq!(err, StatsError::InvalidParameter { name: "passing_bablok_max_n", value: over_n as f64 });

    let err_c = passing_bablok_regression_cancellable(&xs, &ys, ConfidenceLevel::DEFAULT_95, None).unwrap_err();
    assert_eq!(err_c, CancellableStatsError::Stats(StatsError::InvalidParameter { name: "passing_bablok_max_n", value: over_n as f64 }));

    let sheet = xy_sheet("pb-over-budget", &xs, &ys);
    let spec = AnalysisSpec::new(
        SheetId::new("pb-over-budget-spec"),
        sheet.id.clone(),
        AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 }),
    )
    .unwrap();
    let err_sheet = run_analysis_cancellable(&sheet, &spec, None).unwrap_err();
    assert_eq!(err_sheet, CancellableStatsError::Stats(StatsError::InvalidParameter { name: "passing_bablok_max_n", value: over_n as f64 }));
}

#[test]
fn passing_bablok_modular_indexing_matches_rotated_reference_with_k_offset() {
    let conf = ConfidenceLevel::DEFAULT_95;
    // Construct datasets with substantial k_offset > 0 (many pairwise slopes < -1),
    // covering both odd and even valid_slopes counts and vertical (+inf) pairs.
    let datasets: [(&str, Vec<f64>, Vec<f64>); 3] = [
        ("negative-odd", vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0], vec![20.0, 17.2, 13.5, 11.8, 7.1, 4.9, 1.0]),
        ("negative-even-with-vertical", vec![1.0, 2.0, 2.0, 3.5, 5.0, 6.5, 8.0, 9.0], vec![18.0, 14.0, 22.0, 10.5, 7.2, 3.1, -1.5, -4.0]),
        (
            "large-k-offset-200",
            (0..200).map(|i| (i as f64) * 0.5).collect(),
            (0..200).map(|i| 500.0 - 2.3 * ((i as f64) * 0.5) + ((i % 7) as f64 - 3.0) * 1.7).collect(),
        ),
    ];

    for (label, xs, ys) in datasets {
        let res = passing_bablok_regression(&xs, &ys, conf).unwrap();
        assert!(res.k_offset > 0, "{label}: expected k_offset > 0 to exercise modular wraparound");

        // Independent reference that explicitly constructs the rotated angular vector.
        let n = xs.len();
        let mut slopes = Vec::new();
        for i in 0..n {
            for j in (i + 1)..n {
                let dx = xs[j] - xs[i];
                let dy = ys[j] - ys[i];
                if dx == 0.0 {
                    if dy != 0.0 {
                        slopes.push(f64::INFINITY);
                    }
                    continue;
                }
                let s = dy / dx;
                if (s + 1.0).abs() > 1e-12 {
                    slopes.push(s);
                }
            }
        }
        slopes.sort_by(f64::total_cmp);
        let k_ref = slopes.iter().take_while(|&&s| s < -1.0).count();
        let n_ref = slopes.len();
        let mut angular = Vec::with_capacity(n_ref);
        angular.extend_from_slice(&slopes[k_ref..]);
        angular.extend_from_slice(&slopes[..k_ref]);
        let slope_ref = if n_ref % 2 == 1 { angular[n_ref / 2] } else { 0.5 * (angular[n_ref / 2 - 1] + angular[n_ref / 2]) };

        assert_eq!(res.valid_slopes, n_ref, "{label}: valid_slopes mismatch");
        assert_eq!(res.k_offset, k_ref, "{label}: k_offset mismatch");
        assert_eq!(res.slope.to_bits(), slope_ref.to_bits(), "{label}: slope must be bit-identical");
    }
}

#[test]
fn passing_bablok_cooperative_cancellation_and_uncancelled_parity() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Uncancelled parity on a small dataset with k_offset > 0.
    let xs_small = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let ys_small = [12.0, 10.1, 8.5, 6.0, 4.2, 1.8, 0.5, -2.0];
    let uncancelled = AtomicBool::new(false);
    let direct = passing_bablok_regression(&xs_small, &ys_small, conf).unwrap();
    let via_cancel = passing_bablok_regression_cancellable(&xs_small, &ys_small, conf, Some(&uncancelled)).unwrap();
    assert_eq!(direct.valid_slopes, via_cancel.valid_slopes);
    assert_eq!(direct.k_offset, via_cancel.k_offset);
    assert_eq!(direct.slope.to_bits(), via_cancel.slope.to_bits());
    assert_eq!(direct.intercept.to_bits(), via_cancel.intercept.to_bits());
    assert_eq!(direct.slope_ci.0.to_bits(), via_cancel.slope_ci.0.to_bits());
    assert_eq!(direct.slope_ci.1.to_bits(), via_cancel.slope_ci.1.to_bits());

    let sheet_small = xy_sheet("pb-cancel-small", &xs_small, &ys_small);
    let spec_small = AnalysisSpec::new(
        SheetId::new("pb-cancel-small-spec"),
        sheet_small.id.clone(),
        AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 }),
    )
    .unwrap();
    let rs_uncancelled = run_analysis_cancellable(&sheet_small, &spec_small, Some(&uncancelled)).unwrap();
    assert_close(scalar(&rs_uncancelled, "Slope"), direct.slope, 1e-12, "uncancelled sheet slope");
    assert_close(scalar(&rs_uncancelled, "Intercept"), direct.intercept, 1e-12, "uncancelled sheet intercept");

    // 2. Pre-cancelled returns Cancelled immediately on both direct and dispatch entry points.
    let pre_cancelled = AtomicBool::new(true);
    assert_eq!(passing_bablok_regression_cancellable(&xs_small, &ys_small, conf, Some(&pre_cancelled)), Err(CancellableStatsError::Cancelled));
    assert_eq!(run_analysis_cancellable(&sheet_small, &spec_small, Some(&pre_cancelled)), Err(CancellableStatsError::Cancelled));

    // 3. Mid-run cancellation on a large within-budget dataset stops promptly without completing full sort.
    let n_large = PASSING_BABLOK_MAX_N;
    let xs_large: Vec<f64> = (0..n_large).map(|i| i as f64).collect();
    let ys_large: Vec<f64> = (0..n_large).map(|i| 2.0 + 1.25 * (i as f64) + ((i % 5) as f64) * 0.1).collect();
    let flag = Arc::new(AtomicBool::new(false));
    let flag_setter = Arc::clone(&flag);
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let barrier_setter = Arc::clone(&barrier);
    let handle = std::thread::spawn(move || {
        barrier_setter.wait();
        flag_setter.store(true, Ordering::Relaxed);
    });
    barrier.wait();
    let mid_res = passing_bablok_regression_cancellable(&xs_large, &ys_large, conf, Some(&flag));
    handle.join().unwrap();
    assert_eq!(mid_res, Err(CancellableStatsError::Cancelled));
}

#[test]
fn mv_glm_oos_batched_and_domain_error_fallback_preserve_exact_predictions() {
    use curvebook_doc::{FormulaTerm, GlmFamily, GlmSpec, ModelFormulaSpec, MultipleVariablesTable, VariableRole};

    // Build training rows for `Y ~ ln(X) + Group` with 4 categorical levels and reference `"G1"`.
    let levels = ["G0", "G1", "G2", "G3"];
    let offsets = [-1.5, 0.0, 2.25, 4.0];
    let build_sheet = |include_domain_errors: bool| {
        let n_train = 16_usize;
        let valid_oos: [(f64, &str); 4] = [(2.0, "G0"), (3.5, "G1"), (5.0, "G2"), (7.25, "G3")];
        let extra = if include_domain_errors { 2 } else { 0 };
        let total_rows = n_train + valid_oos.len() + 1 + extra;
        let mut mv = MultipleVariablesTable::new(3, total_rows).unwrap();
        mv.variables[0].title = String::from("Y");
        mv.variables[1].title = String::from("X");
        mv.variables[2].title = String::from("Group");
        mv.variables[2].role = VariableRole::Categorical;
        for r in 0..n_train {
            let g = r % levels.len();
            let x = 1.0 + (r as f64) * 0.75;
            let noise = ((r % 3) as f64 - 1.0) * 0.05;
            mv.variables[0].cells[r] = Cell::number(1.5 + 2.0 * x.ln() + offsets[g] + noise);
            mv.variables[1].cells[r] = Cell::number(x);
            mv.variables[2].cells[r] = Cell::text(levels[g]);
        }
        // Valid OOS rows (blank Y) + 1 unseen-level OOS row skipped prior to compilation.
        for (i, &(x, grp)) in valid_oos.iter().enumerate() {
            mv.variables[1].cells[n_train + i] = Cell::number(x);
            mv.variables[2].cells[n_train + i] = Cell::text(grp);
        }
        mv.variables[1].cells[n_train + valid_oos.len()] = Cell::number(4.0);
        mv.variables[2].cells[n_train + valid_oos.len()] = Cell::text("Unseen");
        if include_domain_errors {
            // Invalid domain for `ln(X)` forces per-row fallback while preserving all valid rows.
            mv.variables[1].cells[n_train + valid_oos.len() + 1] = Cell::number(0.0);
            mv.variables[2].cells[n_train + valid_oos.len() + 1] = Cell::text("G0");
            mv.variables[1].cells[n_train + valid_oos.len() + 2] = Cell::number(-2.5);
            mv.variables[2].cells[n_train + valid_oos.len() + 2] = Cell::text("G2");
        }
        DataSheet::new(SheetId::new("mv-oos-cmp"), "MV OOS", TableArchetype::MultipleVariables(mv)).unwrap()
    };

    let spec = AnalysisKind::GeneralizedLinearModel(GlmSpec {
        family: GlmFamily::Linear,
        response_column: 0,
        predictor_columns: vec![1, 2],
        reference_levels: vec![(2, String::from("G1"))],
        formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Ln(1), FormulaTerm::Main(2)] }),
        ..Default::default()
    });
    let res_batched = run_kind(&build_sheet(false), spec.clone()).unwrap();
    let res_fallback = run_kind(&build_sheet(true), spec).unwrap();

    let tab_batched = tab_by_id(&res_batched, "glm-oos-predictions");
    let tab_fallback = tab_by_id(&res_fallback, "glm-oos-predictions");
    assert_eq!(tab_batched.row_labels, vec!["Row 17", "Row 18", "Row 19", "Row 20"]);
    assert_eq!(tab_fallback.row_labels, tab_batched.row_labels);
    for r in 0..4 {
        assert_approx(cell_num(&tab_fallback.rows[r][0]), cell_num(&tab_batched.rows[r][0]), 1e-12, "fallback OOS fit matches batched");
    }
}

#[test]
fn mv_glm_high_cardinality_categorical_and_oos_scale_cleanly() {
    use curvebook_doc::{GlmFamily, GlmSpec, MultipleVariablesTable, VariableRole};

    // 120 categorical levels * 3 training replicates + 360 OOS rows across all levels.
    let n_levels = 120_usize;
    let reps = 3_usize;
    let n_train = n_levels * reps;
    let mut mv = MultipleVariablesTable::new(2, n_train + n_train).unwrap();
    mv.variables[0].title = String::from("Y");
    mv.variables[1].title = String::from("Factor");
    mv.variables[1].role = VariableRole::Categorical;
    for lvl in 0..n_levels {
        let lbl = format!("L{lvl:03}");
        let mean_y = 10.0 + (lvl as f64) * 0.5;
        for rep in 0..reps {
            let r = lvl * reps + rep;
            let delta = (rep as f64 - 1.0) * 0.25;
            mv.variables[0].cells[r] = Cell::number(mean_y + delta);
            mv.variables[1].cells[r] = Cell::text(lbl.clone());
            mv.variables[1].cells[n_train + r] = Cell::text(lbl.clone());
        }
    }
    let sheet = DataSheet::new(SheetId::new("mv-hi-cat"), "High Card GLM", TableArchetype::MultipleVariables(mv)).unwrap();
    let res = run_kind(
        &sheet,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1],
            reference_levels: vec![(1, String::from("L050"))],
            ..Default::default()
        }),
    )
    .unwrap();

    let oos_tab = tab_by_id(&res, "glm-oos-predictions");
    assert_eq!(oos_tab.rows.len(), n_train);
    for lvl in 0..n_levels {
        let expected = 10.0 + (lvl as f64) * 0.5;
        assert_approx(cell_num(&oos_tab.rows[lvl * reps][0]), expected, 1e-8, "high-cardinality OOS prediction");
    }
}

#[test]
fn hv_regression_oos_aliasing_generated_seq_exclusions_and_checklist_guards() {
    use curvebook_doc::{GlmFamily, GlmSpec, ResultCell, SequenceProgression, SubcolumnMode, XColumnMode, XyTable};
    use curvebook_math::DenseMatrix;
    use curvebook_stats_regression::glm_ext::predict_linear_oos;

    // 1. predict_linear_oos flags non-zero sub-picomolar query (1e-15) on an aliased/NaN beta as NaN,
    //    while an exact 0.0 query on the aliased column stays finite.
    let x_new = DenseMatrix::from_row_major(2, 2, vec![1.0, 1e-15, 1.0, 0.0]).unwrap();
    let beta = [2.0, f64::NAN];
    let cov = vec![vec![0.25, 0.0], vec![0.0, 0.0]];
    let preds = predict_linear_oos(&x_new, &beta, &cov, 1.0, 10.0, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(preds[0].fit.is_nan() && preds[0].se_fit.is_nan(), "sub-picomolar query on aliased column must be NaN");
    assert!((preds[1].fit - 2.0).abs() < 1e-12 && preds[1].se_fit.is_finite(), "exact zero on aliased column stays finite");

    // 2. Constant-predictor linear GLM (aliased with intercept -> df_model == 0) emits ResultCell::Empty for Regression MS.
    let mut xy0 = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for r in 0..6 {
        xy0.x_cells[r][0] = Cell::number(5.0);
        xy0.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 2.0 + (r % 2) as f64);
    }
    let sh0 = DataSheet::new(SheetId::new("xy-df0"), "DF0", TableArchetype::Xy(xy0)).unwrap();
    let res_df0 = run_kind(
        &sh0,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![0],
            ..Default::default()
        }),
    )
    .unwrap();
    let anova_tab = tab_by_id(&res_df0, "glm-linear-anova");
    assert_eq!(anova_tab.rows[0][2], ResultCell::Empty, "Regression MS must be Empty when df_model == 0");

    // 3. XY GLM on GeneratedSequence table honors excluded X cells in excluded_cells and omitted_excluded.
    let mut xy_gen = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    xy_gen.x_mode = XColumnMode::GeneratedSequence { start: 1.0, step: 1.0, progression: SequenceProgression::Arithmetic };
    for r in 0..6 {
        xy_gen.data_sets[0].cells[r][0] = Cell::number(((r + 1) * 3) as f64 + (r % 2) as f64);
    }
    xy_gen.x_cells[2][0].excluded = true;
    let sh_gen = DataSheet::new(SheetId::new("xy-gen-glm"), "GenSeq GLM", TableArchetype::Xy(xy_gen)).unwrap();
    let res_gen = run_kind(
        &sh_gen,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![0],
            ..Default::default()
        }),
    )
    .unwrap();
    let acc = res_gen.observation_accounting.as_ref().expect("accounting");
    assert_eq!(acc.analyzed, 5);
    assert_eq!(acc.excluded_cells, 1);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.omitted_missing, 0);

    // 4. Logistic GLM checklist never fabricates AUC = 0.500 when roc_auc is unavailable,
    //    and never emits "P = < 0.0001".
    let mut xy_log = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    for r in 0..10 {
        xy_log.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_log.data_sets[0].cells[r][0] = Cell::number(if r >= 5 { 1.0 } else { 0.0 });
    }
    let sh_log = DataSheet::new(SheetId::new("xy-log-sep"), "Sep Log", TableArchetype::Xy(xy_log)).unwrap();
    let res_log = run_kind(
        &sh_log,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Logistic,
            response_column: 0,
            predictor_columns: vec![0],
            ..Default::default()
        }),
    )
    .unwrap();
    let log_item = res_log.checklist.iter().find(|c| c.assumption == "Logistic separation & calibration").expect("logistic checklist");
    let log_metric = log_item.diagnostic_metric.as_deref().expect("metric");
    assert!(!log_metric.contains("P = <"), "must never emit 'P = <': {log_metric}");
    assert!(!log_metric.contains("NaN"), "must never print raw NaN: {log_metric}");

    // 5. GLM profile-likelihood CI remains scale-invariant for femtomolar (1e-16) and extreme (1e-160 / 1e160) nuisance predictors.
    let y_pr = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let x1_pr = [-3.0, -2.5, -2.0, -1.5, -1.0, -0.5, 0.0, 0.5, 1.0, 1.5, 2.0, 0.2, 2.5, 3.0];
    let x2_pr = [1.0, -1.0, 2.0, -2.0, 1.5, -0.5, 0.5, -1.5, 1.0, -1.0, 0.5, 2.0, -0.5, 1.0];
    let run_profile_with_nuisance_scale = |nuisance_scale: f64| {
        let mut mv = curvebook_doc::MultipleVariablesTable::new(3, y_pr.len()).unwrap();
        mv.variables[0].title = String::from("Y");
        mv.variables[1].title = String::from("X1");
        mv.variables[2].title = String::from("Nuisance");
        for i in 0..y_pr.len() {
            mv.variables[0].cells[i] = Cell::number(y_pr[i]);
            mv.variables[1].cells[i] = Cell::number(x1_pr[i]);
            mv.variables[2].cells[i] = Cell::number(x2_pr[i] * nuisance_scale);
        }
        let sh = DataSheet::new(SheetId::new("glm-prof-nuis"), "Prof Nuis", TableArchetype::MultipleVariables(mv)).unwrap();
        let res = run_kind(
            &sh,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 0,
                predictor_columns: vec![1, 2],
                ci_method: curvebook_doc::RegressionCiMethod::ProfileLikelihood,
                ..Default::default()
            }),
        )
        .unwrap();
        let ratios_tab = tab_by_id(&res, "glm-logistic-ratios");
        let ci_col = ratios_tab.column_headers.iter().position(|h| h.contains("CI (beta)")).expect("beta CI column");
        // Row 1 is X1.
        match &ratios_tab.rows[1][ci_col] {
            ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } => (*lo, *hi),
            other => panic!("scale={nuisance_scale:e}: expected finite profile CI for X1, got {other:?}"),
        }
    };
    let (base_lo, base_hi) = run_profile_with_nuisance_scale(1.0);
    for scale in [1e-16_f64, 1e-160_f64, 1e160_f64] {
        let (lo, hi) = run_profile_with_nuisance_scale(scale);
        assert_approx(lo, base_lo, 1e-5, &format!("profile CI lo at scale={scale:e}"));
        assert_approx(hi, base_hi, 1e-5, &format!("profile CI hi at scale={scale:e}"));
    }
}

#[test]
fn regression_constant_y_weighted_oos_no_intercept_logistic_poisson_boundary_and_pb_band() {
    use curvebook_doc::{GlmWeightSpec, PassingBablokSpec, WeightingScheme};
    use curvebook_stats_regression::regression::passing_bablok_regression;

    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. CB-1544: Constant response in multiple linear regression must yield R^2 = 0, F = 0, P = 1
    //    (not spurious R^2 = 1, F = Inf, P = 0 from 1-ULP rounding in ybar).
    for &(y_const, n) in &[(0.1_f64, 3_usize), (0.1, 6), (0.1, 12), (0.7, 6), (7.4, 3), (7.4, 12), (98.6, 6)] {
        let x_data: Vec<f64> = (1..=n).flat_map(|i| [1.0, i as f64]).collect();
        let x = DenseMatrix::from_row_major(n, 2, x_data).unwrap();
        let y = vec![y_const; n];
        let fit = multiple_linear_regression(&x, &y, &["Intercept".into(), "X".into()], true, false, conf).unwrap();
        assert_eq!(fit.r_squared, 0.0, "y={y_const}, n={n}: R^2 must be 0");
        assert_eq!(fit.f_statistic, 0.0, "y={y_const}, n={n}: F must be 0");
        assert_eq!(fit.f_p_value, 1.0, "y={y_const}, n={n}: P must be 1");
    }

    // 2. CB-1581: Weighted linear GLM OOS prediction intervals incorporate model variance weighting (1/Y^2).
    let mut mv_w = curvebook_doc::MultipleVariablesTable::new(2, 8).unwrap();
    mv_w.variables[0].title = String::from("Y");
    mv_w.variables[1].title = String::from("X");
    let xs_w = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
    let ys_w = [2.2, 3.7, 10.8, 19.0, 42.0, 96.0, 210.0];
    for i in 0..xs_w.len() {
        mv_w.variables[0].cells[i] = Cell::number(ys_w[i]);
        mv_w.variables[1].cells[i] = Cell::number(xs_w[i]);
    }
    mv_w.variables[1].cells[7] = Cell::number(80.0); // blank Y -> OOS prediction row
    let sh_w = DataSheet::new(SheetId::new("wls-oos"), "WLS OOS", TableArchetype::MultipleVariables(mv_w)).unwrap();
    let res_w = run_kind(
        &sh_w,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1],
            weights: GlmWeightSpec::Scheme(WeightingScheme::RelativeSquare),
            ..Default::default()
        }),
    )
    .unwrap();
    let oos_tab = tab_by_id(&res_w, "glm-oos-predictions");
    let ci_hw = match oos_tab.rows[0][2] {
        ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } => 0.5 * (hi - lo),
        ref other => panic!("expected finite CI, got {other:?}"),
    };
    let pi_hw = match oos_tab.rows[0][3] {
        ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } => 0.5 * (hi - lo),
        ref other => panic!("expected finite weighted PI, got {other:?}"),
    };
    assert!(pi_hw > 2.0 * ci_hw && pi_hw > 30.0 && pi_hw < 40.0, "expected 1/Y^2 PI half-width ~33.6, got {pi_hw} (CI hw={ci_hw})");
    assert!(oos_tab.footnotes.iter().any(|f| f.contains("MSE / w_new")));

    // 3. CB-1582 & CB-1586: Passing-Bablok preserves finite one-sided CI limits, never reports unbounded CIs as bias,
    //    and its band spans all lines inside both parameter intervals (slope 0.9..1.2, intercept -4.5..2.5).
    let pb_tied = passing_bablok_regression(&[1.0, 1.0, 2.0, 3.0, 4.0], &[1.0, 1.1, 2.0, 3.0, 4.0], conf).unwrap();
    assert!((pb_tied.slope_ci.0 - 0.9).abs() < 1e-12, "finite lower slope bound 0.9 must be preserved, got {:?}", pb_tied.slope_ci);
    assert!(pb_tied.slope_ci.1.is_infinite() && pb_tied.slope_ci.1.is_sign_positive());
    let sh_pb = mv_num_sheet("pb-tied", &[("X", &[1.0, 1.0, 2.0, 3.0, 4.0]), ("Y", &[1.0, 1.1, 2.0, 3.0, 4.0])]);
    let rs_pb = run_kind(&sh_pb, AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).unwrap();
    let pb_params = tab_by_id(&rs_pb, "pb-parameters");
    assert!(matches!(&pb_params.rows[0][2], ResultCell::Text(t) if t.contains("includes 1")));
    assert!(matches!(&pb_params.rows[1][2], ResultCell::Text(t) if t.contains("includes 0")));
    assert!(rs_pb.checklist.iter().any(|c| c.assumption == "Method equivalence against Y = X" && c.explanation.contains("no evidence")));

    let sh_band = mv_num_sheet("pb-band", &[("X", &[10.0, 10.0, 20.0, 30.0, 40.0, 50.0]), ("Y", &[10.0, 11.0, 20.0, 31.0, 39.0, 51.0])]);
    let rs_band = run_kind(&sh_band, AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).unwrap();
    let mid_pt = rs_band.fitted_curves[0].points.iter().find(|pt| (pt.x - 30.0).abs() < 1e-9).expect("midpoint x=30");
    assert_approx(mid_pt.ci_lower.unwrap(), -4.5 + 0.9 * 30.0, 1e-9, "PB band lower at x=30");
    assert_approx(mid_pt.ci_upper.unwrap(), 2.5 + 1.2 * 30.0, 1e-9, "PB band upper at x=30");

    // 4. CB-1584: Logistic regression without intercept on X=1..6, Y=[0,0,0,1,1,1] converges to exact MLE (not separated).
    let x_noint = DenseMatrix::from_row_major(6, 1, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
    let y_noint = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let log_noint = multiple_logistic_regression(&x_noint, &y_noint, &["X".into()], false, conf).unwrap();
    assert!(!log_noint.separation_detected, "no-intercept model with positive X must not be flagged separated");
    assert!(log_noint.converged);
    // oracle: exact analytical binomial MLE from score equation sum x_i (y_i - logistic(b*x_i)) = 0 and Fisher info.
    assert_approx(log_noint.terms[0].beta, 0.21637, 2e-4, "no-intercept logistic MLE slope");
    assert_approx(log_noint.terms[0].se, 0.24003, 2e-4, "no-intercept logistic MLE SE");

    // 5. CB-1585: Poisson GLM sheet with an all-zero control group renders fit with unavailable SEs and boundary warning.
    let sh_p0 = mv_num_sheet("pois-zero-grp", &[("Y", &[0.0, 0.0, 0.0, 3.0, 5.0, 4.0]), ("X", &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0])]);
    let rs_p0 = run_kind(&sh_p0, glm_kind(GlmFamily::Poisson, 0, vec![1], vec![], false)).unwrap();
    assert!(rs_p0.checklist.iter().any(|c| c.assumption == "Poisson IRLS convergence" && c.status == ChecklistStatus::Warn));
    let p_params = tab_by_id(&rs_p0, "glm-poisson-params");
    assert!(p_params.footnotes.iter().any(|f| f.contains("Zero-count boundary separation")));

    // 6. CB-1624: Non-nested linear GLM comparison (x1 + x2 vs x3) omits Extra-SS F/P with footnote and keeps Delta AICc.
    use curvebook_doc::{FormulaTerm, ModelFormulaSpec};
    let x1 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let x2 = [2.0, 1.0, 4.0, 3.0, 6.0, 5.0, 8.0, 7.0, 10.0, 9.0];
    let x3 = [5.0, 1.0, 8.0, 2.0, 9.0, 3.0, 7.0, 4.0, 6.0, 10.0];
    let y_nn: Vec<f64> = (0..10).map(|i| 1.0 + 2.0 * x1[i] - 0.5 * x2[i] + 0.1 * ((i % 3) as f64)).collect();
    let sh_nn = mv_num_sheet("lin-nn", &[("Y", &y_nn), ("X1", &x1), ("X2", &x2), ("X3", &x3)]);
    let rs_nn = run_kind(
        &sh_nn,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1, 2, 3],
            formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(1), FormulaTerm::Main(2)] }),
            nested_comparison: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(3)] }),
            ..GlmSpec::default()
        }),
    )
    .unwrap();
    assert!(rs_nn.lookup_scalar("Nested P value", None).is_none_or(f64::is_nan), "non-nested linear F P must be omitted/NaN");
    assert!(rs_nn.lookup_scalar("Delta AICc (full - reduced)", None).is_some_and(f64::is_finite));
    let nn_tab = tab_by_id(&rs_nn, "glm-nested-comparison");
    assert!(nn_tab.footnotes.iter().any(|f| f.contains("not nested")), "expected not-nested footnote: {:?}", nn_tab.footnotes);

    // 7. CB-1590: Poisson residual tab and diagnostics tab agree on Pearson/deviance residuals for rare-event means.
    let y_rare = [0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 5.0, 12.0];
    let x_rare = [-30.0, -25.0, -20.0, -15.0, 0.0, 1.0, 2.0, 3.0];
    let sh_rare = mv_num_sheet("pois-rare-parity", &[("Y", &y_rare), ("X", &x_rare)]);
    let rs_rare = run_kind(
        &sh_rare,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Poisson,
            response_column: 0,
            predictor_columns: vec![1],
            emit_influence_diagnostics: true,
            ..GlmSpec::default()
        }),
    )
    .unwrap();
    let res_tab = tab_by_id(&rs_rare, "glm-poisson-residuals");
    let diag_tab = tab_by_id(&rs_rare, "glm-poisson-diagnostics");
    for r in 0..res_tab.rows.len() {
        assert_eq!(res_tab.rows[r][2], diag_tab.rows[r][2], "row {r} Pearson residual mismatch between residuals and diagnostics tabs");
        assert_eq!(res_tab.rows[r][3], diag_tab.rows[r][3], "row {r} Deviance residual mismatch between residuals and diagnostics tabs");
    }
}

#[test]
fn quasi_separation_visible_only_in_the_step_direction_is_reported() {
    // Every row of group A is an event while group B is mixed, so the group-A coefficient diverges
    // (Albert & Anderson 1984). R `glm(y ~ 0 + a + b, binomial)` drives it past 20 with an SE near 8000.
    let conf = ConfidenceLevel::DEFAULT_95;
    let y = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0];
    let one_hot: Vec<f64> = (0..9).flat_map(|i| if i < 5 { [1.0, 0.0] } else { [0.0, 1.0] }).collect();
    let fit = multiple_logistic_regression(&DenseMatrix::from_row_major(9, 2, one_hot).unwrap(), &y, &["A".into(), "B".into()], false, conf).unwrap();
    assert!(fit.separation_detected && !fit.converged, "separation {} converged {}", fit.separation_detected, fit.converged);

    // The same defect with an intercept: a covariate that overlaps within group B hides the separation from the coefficients.
    let y2 = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.0];
    let x2 = [-3.0, 2.0, 1.0, -2.0, 0.5, 1.0, 2.0, -1.0, -2.0, 0.0];
    let rows: Vec<f64> = (0..10).flat_map(|i| [1.0, if i < 5 { 1.0 } else { 0.0 }, x2[i]]).collect();
    let names = ["Intercept".to_owned(), "A".to_owned(), "X".to_owned()];
    let fit = multiple_logistic_regression(&DenseMatrix::from_row_major(10, 3, rows).unwrap(), &y2, &names, false, conf).unwrap();
    assert!(fit.separation_detected && !fit.converged, "separation {} converged {}", fit.separation_detected, fit.converged);
}

#[test]
fn poisson_with_tiny_fitted_means_converges_when_the_maximum_exists() {
    // Rows with positive counts already identify both coefficients, so the maximum is finite
    // (Correia, Guimarães & Zylkin 2019, arXiv:1903.01633) however small the fitted means get.
    let xs = [-30.0, -25.0, -20.0, -15.0, 0.0, 1.0, 2.0, 3.0];
    let y = [0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 5.0, 12.0];
    let x = DenseMatrix::from_row_major(8, 2, xs.iter().flat_map(|&v| [1.0, v]).collect()).unwrap();
    let fit = multiple_poisson_regression(&x, &y, &["Intercept".into(), "x".into()], false, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(fit.converged);
}

#[test]
fn issue_647_logistic_finite_fit_standardized_slope_exceeds_25() {
    let conf = ConfidenceLevel::DEFAULT_95;
    // 1. Correlated predictors: x2 = x1 + 0.02 * u is an exact invertible linear reparameterization
    //    of (x1, u), yielding finite standardized slopes around -172 and +173 (> 25) with full overlap.
    //    oracle: exact analytical linear reparameterization invariance and binomial score equation X^T(y - mu) = 0 (McCullagh & Nelder 1989).
    let x1 = [-2.0, -1.8, -1.5, -1.2, -1.0, -0.8, -0.5, -0.2, 0.0, 0.2, 0.5, 0.8, 1.0, 1.2, 1.5, 1.8, 2.0, -0.6, 0.6, 0.1];
    let u = [-1.5, -0.5, -1.2, 0.4, -0.8, 0.9, -1.0, 0.6, -0.3, 0.8, -0.4, 1.1, -0.7, 1.3, -0.2, 1.4, 0.5, 1.2, -1.1, 0.2];
    let x2: Vec<f64> = x1.iter().zip(u.iter()).map(|(&a, &b)| a + 0.02 * b).collect();
    let y = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0];
    let names = ["Intercept".to_owned(), "X1".to_owned(), "X2".to_owned()];

    let x_orth = DenseMatrix::from_row_major(x1.len(), 3, (0..x1.len()).flat_map(|i| [1.0, x1[i], u[i]]).collect()).unwrap();
    let fit_orth = multiple_logistic_regression(&x_orth, &y, &names, false, conf).unwrap();
    assert!(fit_orth.converged && !fit_orth.separation_detected);

    let x_corr = DenseMatrix::from_row_major(x1.len(), 3, (0..x1.len()).flat_map(|i| [1.0, x1[i], x2[i]]).collect()).unwrap();
    let fit_corr = multiple_logistic_regression(&x_corr, &y, &names, false, conf).unwrap();
    assert!(
        fit_corr.converged && !fit_corr.separation_detected,
        "finite correlated logistic fit must converge without separation (converged={}, sep={})",
        fit_corr.converged,
        fit_corr.separation_detected
    );
    assert_close(fit_corr.terms[0].beta, fit_orth.terms[0].beta, 1e-6, "reparameterized intercept");
    assert_close(fit_corr.terms[1].beta, fit_orth.terms[1].beta - 50.0 * fit_orth.terms[2].beta, 1e-5, "reparameterized beta1");
    assert_close(fit_corr.terms[2].beta, 50.0 * fit_orth.terms[2].beta, 1e-5, "reparameterized beta2");
    assert_close(fit_corr.deviance_residual, fit_orth.deviance_residual, 1e-6, "reparameterized deviance");

    // 2. Heavy-tailed single predictor with overlapping center: standardized slope ~ 73.4 (> 25).
    let xh = [-100.0, -1.5, -1.0, -0.5, -0.2, 0.0, 0.2, 0.5, 1.0, 1.5, 100.0, -0.8, 0.8, -0.3, 0.3];
    let yh = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0];
    let xh_mat = DenseMatrix::from_row_major(xh.len(), 2, xh.iter().flat_map(|&v| [1.0, v]).collect()).unwrap();
    let fit_h = multiple_logistic_regression(&xh_mat, &yh, &["Intercept".into(), "X".into()], false, conf).unwrap();
    assert!(
        fit_h.converged && !fit_h.separation_detected,
        "heavy-tailed overlapping logistic fit must converge without separation (converged={}, sep={})",
        fit_h.converged,
        fit_h.separation_detected
    );
    let score0: f64 = yh.iter().zip(fit_h.predicted_probs.iter()).map(|(&yi, &pi)| yi - pi).sum();
    let score1: f64 = xh.iter().zip(yh.iter().zip(fit_h.predicted_probs.iter())).map(|(&xi, (&yi, &pi))| xi * (yi - pi)).sum();
    assert!(score0.abs() < 1e-6 && score1.abs() < 1e-6, "MLE score must vanish: ({score0:e}, {score1:e})");

    // Sheet entry point reports converged without separation warning.
    let rs = run_kind(&mv_num_sheet("log-corr", &[("Y", &y), ("X1", &x1), ("X2", &x2)]), glm_kind(GlmFamily::Logistic, 0, vec![1, 2], vec![], false))
        .unwrap();
    assert_eq!(scalar_opt(&rs, "Converged", None), Some(1.0));
    assert!(rs.checklist.iter().any(|c| c.assumption == "Logistic separation & calibration" && c.status == ChecklistStatus::Info));

    // Degenerate edge cases remain rejected cleanly.
    let x_nan = DenseMatrix::from_row_major(4, 2, vec![1.0, f64::NAN, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0]).unwrap();
    assert!(multiple_logistic_regression(&x_nan, &[0.0, 0.0, 1.0, 1.0], &["I".into(), "X".into()], false, conf).is_err());
    let x_inf = DenseMatrix::from_row_major(4, 2, vec![1.0, f64::INFINITY, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0]).unwrap();
    assert!(multiple_logistic_regression(&x_inf, &[0.0, 0.0, 1.0, 1.0], &["I".into(), "X".into()], false, conf).is_err());
}
