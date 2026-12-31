//! Generated `honest-methods` guard tests for `Multivariate` (PCA, PCR, CorrelationMatrix,
//! Clustering, MultipleImputation), `AreaUnderCurve`, `CurveCalculus`, `FractionOfTotal`,
//! `RowStatistics`, `Transform` (all 8 variants), and `Dirty`/`Failed`/`Imported`/`ImportedStale`
//! status variants.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, AsymmetricCiTransformPolicy, AucBaseline, BaselineKind, BaselineOperation, Cell,
    ClusterDirection, ClusterDistance, ClusterLinkage, ColumnSimulationSpec, ConfidenceLevel, ContingencySimDesign, ContingencySimulationSpec,
    CorrelationMethod, CurveCalculusOp, CurveCalculusSpec, DataSheet, DerivedColumnFormula, ErrorPropagationMode, ExtractColumnRef,
    ExtractRoleBindings, FractionDenominator, FractionOfTotalSpec, KMeansAlgorithm, MathTransformPreset, MultivariateSpec, NormalizeAnchor,
    PcaRetentionRule, PharmacologyTransformPreset, ProportionCiMethod, ResultStatus, RowStatisticsSpec, RowSummaryKind, SheetId, SimulationMode,
    SimulationNoise, TableKind, TransformAnalysisSpec, VariableRole,
};
use serde_json::json;

use super::{
    SeededGen, assert_no_violations, build_grouped_sheet_simple, build_mv_sheet, check_universal_honesty, doc_session, exec_report, exec_spec,
    exec_spec_allow_failed, fetch_plain_reports, make_imported_snapshot_doc, methods_prose_only, push_if_missing, push_if_present, tab_by_id,
    tab_has_text_cell,
};
use crate::common::{col_sheet, contingency_sheet, ok_cmd, xy_rep_sheet, xy_sheet};
use curvebook_engine::Session;

fn make_mv_sheets(rng: &mut SeededGen) -> Vec<DataSheet> {
    let n = 14_usize;
    let mut c0 = Vec::with_capacity(n);
    let mut c1 = Vec::with_capacity(n);
    let mut c2 = Vec::with_capacity(n);
    let mut c3 = Vec::with_capacity(n);
    let mut c_out = Vec::with_capacity(n);
    let mut c_const = Vec::with_capacity(n);
    for i in 0..n {
        let cluster = (i % 3) as f64;
        let x0 = 10.0 * cluster + 1.0 + rng.jitter(0.8);
        let x1 = 5.0 * cluster + 0.5 * x0 + rng.jitter(0.7);
        let x2 = 20.0 - 4.0 * cluster + rng.jitter(0.9);
        let x3 = 2.0 + 0.4 * (i as f64) + rng.jitter(0.5);
        c0.push(Cell::number(x0));
        c1.push(Cell::number(x1));
        c2.push(Cell::number(x2));
        c3.push(Cell::number(x3));
        c_out.push(Cell::number(3.0 + 0.8 * x0 - 0.5 * x2 + rng.jitter(0.4)));
        c_const.push(Cell::number(7.0));
    }
    let ds_mv = build_mv_sheet(
        "mv-main",
        "Multivariate Panel",
        &[
            ("FeatA", None, c0.clone()),
            ("FeatB", None, c1.clone()),
            ("FeatC", None, c2.clone()),
            ("FeatD", None, c3.clone()),
            ("Outcome", None, c_out),
        ],
    );

    // Correlation table with one constant column (creates undefined pairs) and small-n exact Spearman sheet.
    let ds_corr_const = build_mv_sheet(
        "mv-corr-const",
        "Corr With Constant",
        &[("Var1", None, c0.clone()), ("Var2", None, c1.clone()), ("ConstantCol", None, c_const)],
    );
    let ds_corr_small = col_sheet(
        "col-corr-sm",
        "Small Spearman",
        &[
            ("S1", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]),
            ("S2", &[2.1, 3.8, 6.2, 7.9, 10.4, 11.7, 14.2]),
            ("S3", &[9.0, 7.5, 6.1, 5.0, 3.9, 2.2, 1.1]),
        ],
    );

    // MI table with missing entries + a collinear predictor column.
    let mut m0 = c0;
    let mut m1 = c1;
    let mut m2 = c2;
    let mut m_col =
        m0.iter().zip(&m1).map(|(a, b)| Cell::number(a.active_number().unwrap_or(0.0) + b.active_number().unwrap_or(0.0))).collect::<Vec<_>>();
    m0[2] = Cell::empty();
    m1[5] = Cell::empty();
    m2[8] = Cell::empty();
    m_col[2] = Cell::empty();
    let ds_mi = build_mv_sheet("mv-mi", "Missing Panel", &[("M0", None, m0), ("M1", None, m1), ("M2", None, m2), ("M_collinear", None, m_col)]);

    vec![ds_mv, ds_corr_const, ds_corr_small, ds_mi]
}

#[test]
fn honest_models_multivariate_pca_pcr_corr_clustering_and_mi() {
    let mut rng = SeededGen::new(0x4D56_0001);
    let mut session = doc_session("Honest Multivariate Suite", make_mv_sheets(&mut rng));
    let mut violations = Vec::new();

    // 1. PCA & PCR (standardize true/false x all 5 retention rules x parallel seed).
    let pca_cases: Vec<(&str, MultivariateSpec, Vec<usize>)> = vec![
        (
            "pca-corr-kaiser-pa",
            MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: Some(42),
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::KaiserOrParallel,
                emit_extra_matrices: true,
            },
            vec![0, 1, 2, 3],
        ),
        (
            "pca-cov-kaiser-nopa",
            MultivariateSpec::Pca {
                standardize: false,
                parallel_analysis_seed: None,
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::KaiserOrParallel,
                emit_extra_matrices: false,
            },
            vec![0, 1, 2, 3],
        ),
        (
            "pca-cov-kaiser-pa",
            MultivariateSpec::Pca {
                standardize: false,
                parallel_analysis_seed: Some(99),
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::KaiserOrParallel,
                emit_extra_matrices: false,
            },
            vec![0, 1, 2, 3],
        ),
        (
            "pca-fixed",
            MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::FixedCount(2),
                emit_extra_matrices: false,
            },
            vec![0, 1, 2, 3],
        ),
        (
            "pca-cumvar",
            MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: Some(7),
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::CumulativeVariancePercent(85.0),
                emit_extra_matrices: false,
            },
            vec![0, 1, 2, 3],
        ),
        (
            "pca-evcut",
            MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::EigenvalueCutoff(0.5),
                emit_extra_matrices: false,
            },
            vec![0, 1, 2, 3],
        ),
        (
            "pca-all",
            MultivariateSpec::Pca {
                standardize: false,
                parallel_analysis_seed: None,
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::SelectAll,
                emit_extra_matrices: false,
            },
            vec![0, 1, 2, 3],
        ),
        (
            "pcr-std",
            MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: Some(11),
                pcr_outcome_column: Some(4),
                retention_rule: PcaRetentionRule::FixedCount(2),
                emit_extra_matrices: false,
            },
            vec![0, 1, 2, 3],
        ),
    ];

    for (id, mv, sel) in pca_cases {
        let mut spec = AnalysisSpec::new(id, "mv-main", AnalysisKind::Multivariate(mv.clone())).expect("pca spec");
        spec.selected_data_sets = sel;
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        if let MultivariateSpec::Pca { standardize, pcr_outcome_column, retention_rule, parallel_analysis_seed, .. } = mv {
            for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
                if standardize {
                    push_if_missing(
                        &mut violations,
                        id,
                        scope,
                        txt,
                        "standardized correlation matrix",
                        "standardized PCA must name correlation matrix",
                    );
                } else {
                    push_if_missing(&mut violations, id, scope, txt, "covariance matrix", "unstandardized PCA must name covariance matrix");
                    // On covariance-matrix PCA, Kaiser threshold is trace(Cov)/p, NOT eigenvalue >= 1!
                    if matches!(retention_rule, PcaRetentionRule::KaiserOrParallel) && parallel_analysis_seed.is_some() {
                        push_if_present(
                            &mut violations,
                            id,
                            scope,
                            txt,
                            "eigenvalue >= 1",
                            "covariance-matrix PCA Kaiser threshold is trace(Cov)/p, not eigenvalue >= 1",
                        );
                    }
                }
                if pcr_outcome_column.is_some() {
                    push_if_missing(&mut violations, id, scope, txt, "Principal component regression (PCR)", "PCR must name PCR");
                    push_if_missing(&mut violations, id, scope, txt, "Outcome", "PCR must name outcome column");
                }
            }
        }
    }

    // 2. CorrelationMatrix (Pearson, Spearman exact/asymptotic, KendallTauB, constant-column undefined pairs).
    let corr_cases = [
        ("corr-pearson", "mv-main", Some(CorrelationMethod::Pearson), false, "Pearson product-moment"),
        ("corr-spearman-lg", "mv-main", Some(CorrelationMethod::Spearman), true, "Spearman rank correlation"),
        ("corr-spearman-sm", "col-corr-sm", Some(CorrelationMethod::Spearman), true, "exact permutation P values"),
        ("corr-kendall", "mv-main", Some(CorrelationMethod::KendallTauB), false, "Kendall's tau-b"),
        ("corr-const-undef", "mv-corr-const", Some(CorrelationMethod::Pearson), false, "Pearson product-moment"),
    ];
    for (id, src, method, spearman_rank, needle) in corr_cases {
        let mut spec =
            AnalysisSpec::new(id, src, AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank, method })).expect("corr");
        if src == "mv-main" {
            spec.selected_data_sets = vec![0, 1, 2, 3];
        }
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, needle, "CorrelationMatrix must name executed correlation/P method");
            push_if_missing(&mut violations, id, scope, txt, "Benjamini-Hochberg", "CorrelationMatrix must name BH FDR adjustment");
        }
    }

    // 3. Clustering (distances x linkages x Lloyd/HartiganWong/MacQueen fallbacks x directions x consensus x ANOVA tab).
    let clust_cases: Vec<(&str, MultivariateSpec)> = vec![
        (
            "cl-euc-ward-hw",
            MultivariateSpec::Clustering {
                k_means_k: Some(3),
                distance: ClusterDistance::Euclidean,
                linkage: ClusterLinkage::Ward,
                k_sweep_max: Some(4),
                consensus_optimal_k: false,
                kmeans_algorithm: KMeansAlgorithm::HartiganWong,
                cluster_direction: ClusterDirection::Rows,
                cut_height: Some(15.0),
                emit_anova_tab: true,
            },
        ),
        (
            "cl-cos-complete-hw-fallback",
            MultivariateSpec::Clustering {
                k_means_k: Some(3),
                distance: ClusterDistance::Cosine,
                linkage: ClusterLinkage::Complete,
                k_sweep_max: None,
                consensus_optimal_k: false,
                kmeans_algorithm: KMeansAlgorithm::HartiganWong, // Must fall back to Lloyd!
                cluster_direction: ClusterDirection::Rows,
                cut_height: None,
                emit_anova_tab: false,
            },
        ),
        (
            "cl-man-upgma-mq-fallback",
            MultivariateSpec::Clustering {
                k_means_k: None,
                distance: ClusterDistance::Manhattan,
                linkage: ClusterLinkage::Upgma,
                k_sweep_max: Some(4),
                consensus_optimal_k: true,
                kmeans_algorithm: KMeansAlgorithm::MacQueen, // Must fall back to Lloyd!
                cluster_direction: ClusterDirection::Both,
                cut_height: None,
                emit_anova_tab: false,
            },
        ),
        (
            "cl-pear-single-cols",
            MultivariateSpec::Clustering {
                k_means_k: Some(2),
                distance: ClusterDistance::Pearson,
                linkage: ClusterLinkage::Single,
                k_sweep_max: None,
                consensus_optimal_k: false,
                kmeans_algorithm: KMeansAlgorithm::Lloyd,
                cluster_direction: ClusterDirection::Columns,
                cut_height: None,
                emit_anova_tab: false,
            },
        ),
    ];
    for (id, mv) in clust_cases {
        let mut spec = AnalysisSpec::new(id, "mv-main", AnalysisKind::Multivariate(mv.clone())).expect("clust");
        spec.selected_data_sets = vec![0, 1, 2, 3];
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        if let MultivariateSpec::Clustering { distance, kmeans_algorithm, emit_anova_tab, .. } = mv {
            let lloyd_fb = distance != ClusterDistance::Euclidean && kmeans_algorithm != KMeansAlgorithm::Lloyd;
            for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
                if lloyd_fb {
                    push_if_missing(&mut violations, id, scope, txt, "Lloyd's algorithm", "non-Euclidean k-means must disclose Lloyd fallback");
                    push_if_present(&mut violations, id, scope, txt, "Hartigan-Wong", "Lloyd fallback must not claim Hartigan-Wong ran");
                    push_if_present(&mut violations, id, scope, txt, "MacQueen", "Lloyd fallback must not claim MacQueen ran");
                }
                // CB-1622: emit_anova_tab is descriptive-only (no P values); check tab & report honesty!
                if emit_anova_tab
                    && let Some(atab) = tab_by_id(&sheet, "kmeans-anova")
                    && atab.column_headers.iter().any(|h| h.eq_ignore_ascii_case("P value"))
                {
                    violations.push(format!("[{id}][tab] kmeans-anova must not emit nominal P values"));
                }
            }
        }
    }

    // 4. MultipleImputation (normal, minimum valid m=2/iters=1, pooled regression with collinear predictor).
    let mi_cases = [
        (
            "mi-basic",
            MultivariateSpec::MultipleImputation {
                imputations_m: 4,
                max_iters: 5,
                seed: 42,
                response_column: Some(1),
                predictor_columns: vec![0, 2],
            },
            vec![0, 1, 2],
        ),
        (
            "mi-min-valid",
            MultivariateSpec::MultipleImputation { imputations_m: 2, max_iters: 1, seed: 7, response_column: None, predictor_columns: vec![] },
            vec![0, 1, 2],
        ),
        (
            "mi-collinear",
            MultivariateSpec::MultipleImputation {
                imputations_m: 3,
                max_iters: 4,
                seed: 13,
                response_column: Some(2),
                predictor_columns: vec![0, 1, 3],
            },
            vec![0, 1, 2, 3],
        ),
    ];
    for (id, mv, sel) in mi_cases {
        let mut spec = AnalysisSpec::new(id, "mv-mi", AnalysisKind::Multivariate(mv.clone())).expect("mi");
        spec.selected_data_sets = sel;
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, "Rubin's (1987)", "MI must cite Rubin's pooling rules");
            if tab_by_id(&sheet, "mi-pooled-regression").is_some_and(|t| tab_has_text_cell(t, "Aliased")) {
                let lower = txt.to_ascii_lowercase();
                if !(lower.contains("aliased") || lower.contains("rank-deficient") || lower.contains("linearly dependent")) {
                    violations.push(format!(
                        "[{id}][{scope}][mi_aliased] MI pooled regression had aliased predictor(s), but methods prose did not mention aliasing"
                    ));
                }
            }
        }
    }

    assert_no_violations("honest_models_multivariate", &violations);
}

#[test]
fn honest_models_auc_curve_calculus_fraction_of_total_and_row_statistics() {
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let ys_single = [1.0, 3.5, 8.0, 12.0, 10.5, 7.0, 4.2, 2.1, 1.0];
    let rep_rows: Vec<&[f64]> = vec![
        &[1.0, 1.2, 0.9],
        &[3.4, 3.6, 3.5],
        &[7.8, 8.2, 8.0],
        &[11.8, 12.3, 11.9],
        &[10.2, 10.8, 10.5],
        &[6.9, 7.2, 7.0],
        &[4.0, 4.4, 4.2],
        &[2.0, 2.2, 2.1],
        &[0.9, 1.1, 1.0],
    ];
    let ds_xy1 = xy_sheet("xy-single", "Single Curve", "Time", &xs, &[("Conc", &ys_single)]);
    let ds_xyrep = xy_rep_sheet("xy-rep", "Replicate Curve", "Time", &xs, &[("Conc", &rep_rows)]);
    let ds_grp = build_grouped_sheet_simple(
        "grp-rs",
        "Row Stats Table",
        &["T1", "T2", "T3"],
        &[("ArmA", &[&[10.0, 12.0, 14.0, 16.0], &[20.0, 22.0, 24.0, 26.0], &[30.0, 33.0, 36.0, 39.0]])],
    );
    let ds_int = contingency_sheet("cnt-int", "Integer Counts", &["R1", "R2"], &["C1", "C2"], &[&[12.0, 8.0], &[5.0, 15.0]]);
    let ds_flt = col_sheet("col-flt", "Continuous Floats", &[("F1", &[1.25, 2.75, 3.50]), ("F2", &[4.15, 5.85, 6.25])]);

    let mut session = doc_session("Honest Curves & Reducers", vec![ds_xy1, ds_xyrep, ds_grp, ds_int, ds_flt]);
    let mut violations = Vec::new();

    // 1. AreaUnderCurve (Fixed/FirstPoint, windows, Bailer on replicates vs single subcolumn, peak filters).
    let auc_cases = [
        (
            "auc-fixed-rowmean",
            "xy-rep",
            AreaUnderCurveSpec { baseline: AucBaseline::Fixed { value: 0.5 }, independent_time_points: false, ..Default::default() },
            95.0,
        ),
        (
            "auc-bailer-rep",
            "xy-rep",
            AreaUnderCurveSpec {
                baseline: AucBaseline::FirstPoint,
                x_min: Some(1.0),
                x_max: Some(7.0),
                independent_time_points: true,
                min_peak_height: 1.0,
                ..Default::default()
            },
            99.0,
        ),
        (
            "auc-bailer-single",
            "xy-single",
            AreaUnderCurveSpec {
                baseline: AucBaseline::Fixed { value: 0.0 },
                independent_time_points: true,
                min_area_fraction: 0.05,
                ..Default::default()
            },
            95.0,
        ),
    ];
    for (id, src, auc, conf_pct) in auc_cases {
        let mut spec = AnalysisSpec::new(id, src, AnalysisKind::AreaUnderCurve(auc.clone())).expect("auc");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, "trapezoidal rule", "AUC must name trapezoidal rule");
            if auc.independent_time_points {
                push_if_missing(&mut violations, id, scope, txt, "Bailer (1988)", "independent_time_points AUC must name Bailer (1988)");
            } else {
                push_if_missing(&mut violations, id, scope, txt, "without a Bailer (1988)", "row-mean-only AUC must disclose no Bailer SE");
            }
        }
    }

    // 2. CurveCalculus: all 6 operations.
    let cc_cases = [
        ("cc-d1", CurveCalculusOp::FirstDerivative, "first numerical differentiation"),
        ("cc-d2", CurveCalculusOp::SecondDerivative, "second numerical differentiation"),
        ("cc-int", CurveCalculusOp::CumulativeIntegral { baseline: 0.5 }, "cumulative trapezoidal integration"),
        ("cc-sg", CurveCalculusOp::SmoothSavitzkyGolay { window: 5, order: 2 }, "Savitzky-Golay"),
        ("cc-ma", CurveCalculusOp::SmoothMovingAverage { window: 3 }, "moving-average"),
        ("cc-lowess", CurveCalculusOp::SmoothLowess { span: 0.5, robustness_iters: 2 }, "LOWESS"),
    ];
    for (id, op, needle) in cc_cases {
        let spec = AnalysisSpec::new(id, "xy-single", AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: op })).expect("cc");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, needle, "CurveCalculus must name executed operation");
        }
    }

    // 3. FractionOfTotal: all 4 denominators x percent/fraction x None/Wilson/ClopperPearson on integer AND float tables!
    let fot_cases = [
        (
            "fot-col-pct-wilson-int",
            "cnt-int",
            FractionOfTotalSpec { denominator: FractionDenominator::ColumnTotal, output_percent: true, ci_method: ProportionCiMethod::Wilson },
            95.0,
        ),
        (
            "fot-row-frac-cp-int",
            "cnt-int",
            FractionOfTotalSpec { denominator: FractionDenominator::RowTotal, output_percent: false, ci_method: ProportionCiMethod::ClopperPearson },
            99.0,
        ),
        (
            "fot-grand-none",
            "cnt-int",
            FractionOfTotalSpec { denominator: FractionDenominator::GrandTotal, output_percent: true, ci_method: ProportionCiMethod::None },
            95.0,
        ),
        (
            "fot-all-none",
            "cnt-int",
            FractionOfTotalSpec { denominator: FractionDenominator::AllThree, output_percent: true, ci_method: ProportionCiMethod::None },
            95.0,
        ),
        // Non-integer continuous float table with Wilson CI requested -> binomial CI NOT computed!
        (
            "fot-wilson-on-floats",
            "col-flt",
            FractionOfTotalSpec { denominator: FractionDenominator::ColumnTotal, output_percent: true, ci_method: ProportionCiMethod::Wilson },
            95.0,
        ),
    ];
    for (id, src, fot, conf_pct) in fot_cases {
        let mut spec = AnalysisSpec::new(id, src, AnalysisKind::FractionOfTotal(fot)).expect("fot");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        let sheet_has_ci = sheet.tabs.iter().any(|tab| {
            let ci_cols: Vec<usize> = tab
                .column_headers
                .iter()
                .enumerate()
                .filter_map(|(idx, h)| (h.contains("Lower CI") || h.contains("Upper CI")).then_some(idx))
                .collect();
            tab.rows
                .iter()
                .any(|row| ci_cols.iter().any(|&c| matches!(row.get(c), Some(curvebook_doc::ResultCell::Number { value, .. }) if value.is_finite())))
        });
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            if fot.ci_method != ProportionCiMethod::None && !sheet_has_ci {
                push_if_present(
                    &mut violations,
                    id,
                    scope,
                    txt,
                    "confidence intervals were computed",
                    "FractionOfTotal on non-integer data omitted binomial CIs, so methods prose must not claim CIs were computed",
                );
            }
        }
    }

    // 4. RowStatistics: all 11 RowSummaryKind variants.
    let rs_cases = [
        ("rs-mean-sd", RowSummaryKind::MeanSd, None, 95.0, "standard deviation (SD)"),
        ("rs-mean-sem", RowSummaryKind::MeanSem, None, 95.0, "standard error of the mean (SEM)"),
        ("rs-mean-cv", RowSummaryKind::MeanCv, None, 95.0, "coefficient of variation (%CV)"),
        ("rs-mean-ci-90", RowSummaryKind::MeanCi, None, 90.0, "90% confidence interval"),
        ("rs-mean-mm", RowSummaryKind::MeanMinMax, None, 95.0, "minimum and maximum bounds"),
        ("rs-total", RowSummaryKind::Total, None, 95.0, "row-wise sum (total)"),
        ("rs-med-q", RowSummaryKind::MedianQuartiles, None, 95.0, "interquartile range (IQR"),
        ("rs-med-mm", RowSummaryKind::MedianMinMax, None, 95.0, "median with minimum and maximum"),
        ("rs-med-pct", RowSummaryKind::MedianPercentiles, Some(90.0), 95.0, "10th and 90th percentiles"),
        ("rs-geo-sd", RowSummaryKind::GeometricMeanSd, None, 95.0, "geometric mean and geometric SD"),
        ("rs-geo-ci-99", RowSummaryKind::GeometricMeanCi, None, 99.0, "99% confidence interval"),
    ];
    for (id, summary, upper_percentile, conf_pct, needle) in rs_cases {
        let mut spec = AnalysisSpec::new(id, "grp-rs", AnalysisKind::RowStatistics(RowStatisticsSpec { summary, upper_percentile })).expect("rs");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, needle, "RowStatistics must name executed summary kind");
        }
    }

    assert_no_violations("honest_models_curves_and_reducers", &violations);
}

#[test]
fn honest_models_transforms_all_eight_variants_and_status_variants() {
    let xs = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
    let ys_a = [10.0, 18.0, 32.0, 54.0, 76.0, 92.0];
    let ys_b = [12.0, 22.0, 39.0, 62.0, 84.0, 98.0];
    let ds_xy = xy_sheet("xy-tr", "Transform XY", "Conc", &xs, &[("Ctrl", &ys_a), ("Drug", &ys_b)]);
    let ds_mv = build_mv_sheet(
        "mv-tr",
        "MV For Select",
        &[
            ("Dose", None, vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0), Cell::number(5.0), Cell::number(6.0)]),
            (
                "Resp",
                None,
                vec![Cell::number(10.0), Cell::number(15.0), Cell::number(22.0), Cell::number(31.0), Cell::number(40.0), Cell::number(55.0)],
            ),
            (
                "Arm",
                Some(VariableRole::Categorical),
                vec![Cell::text("A"), Cell::text("A"), Cell::text("A"), Cell::text("B"), Cell::text("B"), Cell::text("B")],
            ),
        ],
    );

    let mut session = doc_session("Honest Transforms & Statuses", vec![ds_xy, ds_mv]);
    let mut violations = Vec::new();

    // All 8 TransformAnalysisSpec variants.
    let transform_cases: Vec<(&str, &str, TransformAnalysisSpec, &str)> = vec![
        (
            "tr-math-log",
            "xy-tr",
            TransformAnalysisSpec::Math {
                x_transform: Some(MathTransformPreset::Log10),
                y_transform: Some(MathTransformPreset::Ln),
                error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
                pharmacology_preset: None,
                interchange_xy: false,
                zero_x_substitute: Some(1e-12),
                asymmetric_ci_policy: AsymmetricCiTransformPolicy::AsymmetricEndpoints,
            },
            "X: log10(X); Y: ln(Y)",
        ),
        (
            "tr-math-lb-preset",
            "xy-tr",
            TransformAnalysisSpec::Math {
                x_transform: None,
                y_transform: None,
                error_propagation: ErrorPropagationMode::ReplicateEndpoints,
                pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
                interchange_xy: false,
                zero_x_substitute: None,
                asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
            },
            "Lineweaver-Burk",
        ),
        (
            "tr-normalize",
            "xy-tr",
            TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::ColumnMin,
                hundred_anchor: NormalizeAnchor::ColumnMax,
                output_percent: true,
                per_data_set: true,
            },
            "0% to 100%",
        ),
        (
            "tr-remove-baseline",
            "xy-tr",
            TransformAnalysisSpec::RemoveBaseline {
                baseline_columns: vec![0],
                operation: BaselineOperation::PercentChange,
                baseline_kind: Some(BaselineKind::ColumnsRowWise(vec![0])),
                retain_unselected_columns: false,
            },
            "percent change",
        ),
        ("tr-prune", "xy-tr", TransformAnalysisSpec::PruneRows { every_k_rows: 2, average_window: true }, "every 2 row(s)"),
        ("tr-transpose", "xy-tr", TransformAnalysisSpec::Transpose { swap_row_and_column_titles: true }, "Matrix transposition"),
        (
            "tr-select",
            "mv-tr",
            TransformAnalysisSpec::SelectAndTransform {
                filter_formula: Some(String::from("[Dose] >= 2")),
                target_archetype: TableKind::Column,
                derived_columns: vec![DerivedColumnFormula::new("DoubleResp", "[Resp] * 2")],
                complete_rows_only: true,
                subject_column: None,
                row_title_column: None,
                contingency_count_column: None,
                include_variable_name_prefixes: false,
                roles: Some(ExtractRoleBindings {
                    response: Some(ExtractColumnRef::Name(String::from("Resp"))),
                    group: Some(ExtractColumnRef::Name(String::from("Arm"))),
                    ..Default::default()
                }),
            },
            "DoubleResp",
        ),
        (
            "tr-simulate-xy",
            "xy-tr",
            TransformAnalysisSpec::Simulate {
                seed: 42,
                row_count: 8,
                replicates: 2,
                x_min: -9.0,
                x_max: -4.0,
                equation_id: String::from("log_agonist_vs_response_4pl"),
                parameters: vec![
                    (String::from("Bottom"), 5.0),
                    (String::from("Top"), 95.0),
                    (String::from("LogEC50"), -6.5),
                    (String::from("HillSlope"), 1.0),
                ],
                noise: SimulationNoise::Gaussian { sd: 1.5 },
                simulation_mode: Some(SimulationMode::XyCurve),
            },
            "RNG seed = 42",
        ),
        (
            "tr-simulate-cont",
            "xy-tr",
            TransformAnalysisSpec::Simulate {
                seed: 9,
                row_count: 2,
                replicates: 1,
                x_min: 0.0,
                x_max: 1.0,
                equation_id: String::new(),
                parameters: vec![],
                noise: SimulationNoise::None,
                simulation_mode: Some(SimulationMode::Contingency2x2(ContingencySimulationSpec {
                    design: ContingencySimDesign::FixedGrandTotal,
                    cell_params: [0.3, 0.2, 0.2, 0.3],
                    fixed_totals: vec![100],
                })),
            },
            "2x2 contingency table simulation",
        ),
        (
            "tr-simulate-col",
            "xy-tr",
            TransformAnalysisSpec::Simulate {
                seed: 17,
                row_count: 5,
                replicates: 1,
                x_min: 0.0,
                x_max: 1.0,
                equation_id: String::new(),
                parameters: vec![],
                noise: SimulationNoise::None,
                simulation_mode: Some(SimulationMode::Column(ColumnSimulationSpec {
                    column_means: vec![10.0, 15.0],
                    within_sd: 1.5,
                    random_effect_sd: Some(0.5),
                    ..Default::default()
                })),
            },
            "multi-group column simulation",
        ),
        (
            "tr-random-sample",
            "mv-tr",
            TransformAnalysisSpec::RandomSample { seed: 123, sample_size: 4, stratify_column: Some(2), proportional_allocation: true },
            "n = 4 rows",
        ),
    ];

    for (id, src, tr, needle) in transform_cases {
        let spec = AnalysisSpec::new(id, src, AnalysisKind::Transform(tr.clone())).expect("tr spec");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, needle, "Transform must describe configured operation");
            push_if_present(&mut violations, id, scope, txt, "confidence intervals and P values", "Transform must not claim CIs and P values");
            // When pharmacology_preset overrides X/Y transforms, prose must not falsely say `X: none; Y: none`!
            if matches!(&tr, TransformAnalysisSpec::Math { pharmacology_preset: Some(_), x_transform: None, y_transform: None, .. }) {
                push_if_present(
                    &mut violations,
                    id,
                    scope,
                    txt,
                    "X: none; Y: none",
                    "pharmacology preset transforms both X and Y and must not state `X: none; Y: none`",
                );
            }
        }
    }

    // Status variants: Dirty, Failed, Imported, ImportedStale.
    // 1. Dirty: run linear regression, then mark Dirty (simulating pending recalc) and verify disclosure.
    let lin_spec = AnalysisSpec::new("st-dirty", "xy-tr", AnalysisKind::LinearRegression(Default::default())).expect("dirty spec");
    let _ = exec_spec(&mut session, &lin_spec);
    let mut dirty_doc = session.document().clone();
    dirty_doc.result_sheet_mut(&SheetId::new("st-dirty")).expect("st-dirty").status = ResultStatus::Dirty;
    let mut dirty_session = Session::from_document(dirty_doc);
    let dirty_sheet = dirty_session.document().result_sheet(&SheetId::new("st-dirty")).expect("dirty").clone();
    let dirty_reports = fetch_plain_reports(&mut dirty_session, "st-dirty");
    check_universal_honesty("status-dirty-linear", &dirty_sheet, &dirty_reports, &mut violations);

    // 2. Failed: run 4PL nonlinear fit with max_iters=1 on oscillating XY data with allow_failed: true
    //    so solver non-convergence produces a committed `ResultStatus::Failed` sheet!
    let ds_osc = xy_sheet("xy-osc-fail", "Oscillating", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y", &[100.0, 0.0, 100.0, 0.0, 100.0])]);
    let mut fail_sess = doc_session("Failed Nonlinear", vec![ds_osc]);
    let mut nl_fail = curvebook_doc::NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_fail.max_iters = 1;
    let fail_spec = AnalysisSpec::new("st-failed", "xy-osc-fail", AnalysisKind::NonlinearRegression(Box::new(nl_fail))).expect("fail spec");
    let failed_sheet = exec_spec_allow_failed(&mut fail_sess, &fail_spec);
    assert!(matches!(failed_sheet.status, ResultStatus::Failed { .. }), "expected Failed status, got {:?}", failed_sheet.status);
    let failed_reports = fetch_plain_reports(&mut fail_sess, "st-failed");
    check_universal_honesty("status-failed-nonlinear", &failed_sheet, &failed_reports, &mut violations);

    // 3. Imported & ImportedStale snapshots.
    for (label, stale) in [("status-imported", false), ("status-imported-stale", true)] {
        let (doc, sid) = make_imported_snapshot_doc(stale);
        let mut imp_session = Session::from_document(doc);
        let sheet = imp_session.document().result_sheet(&sid).expect("imp").clone();
        let reports = fetch_plain_reports(&mut imp_session, sid.as_str());
        check_universal_honesty(label, &sheet, &reports, &mut violations);
        for fmt in ["markdown", "latex"] {
            let txt = exec_report(&mut imp_session, sid.as_str(), fmt, "methods");
            for v in curvebook_testkit::metamorphic::check_methods_report_honesty(&sheet, &txt) {
                violations.push(format!("[{label}][{fmt}/methods][oracle:{}] {}", v.code, v.detail));
            }
        }
    }

    // Also verify mutating a source table while a sheet is frozen produces FrozenStale disclosure.
    let mut frozen_doc = session.document().clone();
    frozen_doc.result_sheet_mut(&SheetId::new("tr-normalize")).expect("tr-normalize").frozen = true;
    let mut frozen_sess = Session::from_document(frozen_doc);
    ok_cmd(&mut frozen_sess, "table.setCell", json!({ "sheet_id": "xy-tr", "row": 0, "col": 0, "value": 99.0 }));
    let frozen_sheet = frozen_sess.document().result_sheet(&SheetId::new("tr-normalize")).expect("frozen").clone();
    if frozen_sheet.status == ResultStatus::FrozenStale {
        let frozen_reports = fetch_plain_reports(&mut frozen_sess, "tr-normalize");
        check_universal_honesty("status-frozen-stale", &frozen_sheet, &frozen_reports, &mut violations);
    }

    assert_no_violations("honest_models_transforms_and_status", &violations);
}

#[test]
fn honest_models_step5_lane3_edge_regressions() {
    use curvebook_doc::{
        AsymmetricCiTransformPolicy, ColumnDesignHint, ColumnTable, CompetingRisksSpec, DescriptiveSpec, MultiplicityMethod, MultiplicitySpec,
        SurvivalAnalysisSpec, TableArchetype,
    };

    let mut violations = Vec::new();
    let nums = |vs: &[f64]| -> Vec<Cell> { vs.iter().map(|&v| if v.is_nan() { Cell::empty() } else { Cell::number(v) }).collect() };

    // 1. F32: Unequal-length integer ColumnTable FractionOfTotal must NOT claim CIs were omitted on blank rows.
    let mut uneq = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).expect("col");
    uneq.data_sets[0].title = String::from("Long");
    uneq.data_sets[1].title = String::from("Short");
    for (r, &v) in [10.0, 20.0, 30.0, 40.0].iter().enumerate() {
        uneq.data_sets[0].cells[r][0] = Cell::number(v);
    }
    for (r, &v) in [15.0, 25.0].iter().enumerate() {
        uneq.data_sets[1].cells[r][0] = Cell::number(v);
    }
    let ds_uneq = DataSheet::new(SheetId::new("col-uneq"), "Unequal Counts", TableArchetype::Column(uneq)).expect("ds");

    // 2. F44: CompetingRisks on SurvivalTable with custom censored_code=1, event_code=2.
    let mut ds_srv_cr = crate::common::survival_sheet(
        "srv-cr",
        "Custom CR",
        &["ArmA", "ArmB"],
        &[
            (1.0, &[Some(2.0), Some(1.0)]),
            (2.0, &[Some(3.0), Some(2.0)]),
            (3.0, &[Some(1.0), Some(2.0)]),
            (4.0, &[Some(2.0), Some(3.0)]),
            (5.0, &[Some(2.0), Some(1.0)]),
            (6.0, &[Some(3.0), Some(2.0)]),
        ],
    );
    if let TableArchetype::Survival(ref mut srv_cr) = ds_srv_cr.archetype {
        srv_cr.censored_code = 1;
        srv_cr.event_code = 2;
    }

    // 3. F33 / F34 / F45: Survival tables for 1-cohort RMST, 3-cohort 99.9% KM, and multi-endpoint MV KM.
    let ds_srv_1 = crate::common::survival_sheet(
        "srv-1",
        "Single Cohort",
        &["Only"],
        &[(2.0, &[Some(1.0)]), (4.0, &[Some(1.0)]), (6.0, &[Some(0.0)]), (8.0, &[Some(1.0)])],
    );
    let ds_srv_3 = crate::common::survival_sheet(
        "srv-3",
        "Three Cohorts",
        &["A", "B", "C"],
        &[
            (1.0, &[Some(1.0), None, None]),
            (2.0, &[Some(1.0), Some(1.0), None]),
            (3.0, &[Some(1.0), None, Some(1.0)]),
            (4.0, &[None, Some(1.0), None]),
            (5.0, &[Some(0.0), None, None]),
            (6.0, &[None, Some(1.0), Some(1.0)]),
            (8.0, &[None, Some(0.0), None]),
            (9.0, &[None, None, Some(0.0)]),
            (12.0, &[None, None, Some(1.0)]),
        ],
    );
    let ds_mv_multi_ep = build_mv_sheet(
        "mv-ep",
        "Multi Endpoint",
        &[
            ("Time", Some(VariableRole::Continuous), nums(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])),
            ("OS", Some(VariableRole::Continuous), nums(&[1.0, 0.0, 1.0, 1.0, 0.0, 1.0])),
            ("PFS", Some(VariableRole::Continuous), nums(&[1.0, 1.0, 0.0, 1.0, 1.0, 0.0])),
            ("DFS", Some(VariableRole::Continuous), nums(&[0.0, 1.0, 1.0, 0.0, 1.0, 1.0])),
        ],
    );

    // 4. F48 (n=3 skipped consensus), F49 (empty predictors), F52 (cov PCA extra), F50 (normal-only QQ), F56 (Math/Simulate/RowStats).
    let ds_mv_n3 = build_mv_sheet(
        "mv-n3",
        "Tiny MV",
        &[("V1", Some(VariableRole::Continuous), nums(&[1.0, 5.0, 9.0])), ("V2", Some(VariableRole::Continuous), nums(&[2.0, 4.0, 10.0]))],
    );
    let ds_mv_mi = build_mv_sheet(
        "mv-mi-auto",
        "MI Auto Preds",
        &[
            ("Resp", Some(VariableRole::Continuous), nums(&[10.0, 12.0, f64::NAN, 16.0, 18.0, 20.0, 22.0, 24.0])),
            ("PredA", Some(VariableRole::Continuous), nums(&[1.0, 2.0, 3.0, 4.0, f64::NAN, 6.0, 7.0, 8.0])),
            ("PredB", Some(VariableRole::Continuous), nums(&[2.0, 3.0, 5.0, 7.0, 11.0, 13.0, 17.0, 19.0])),
        ],
    );
    let ds_col_signed = col_sheet("col-sign", "Signed", &[("G1", &[-2.0, 0.0, 2.0, 4.0, 6.0, 8.0]), ("G2", &[1.0, 3.0, 5.0, 7.0, 9.0, 11.0])]);
    let ds_xy_raw = xy_sheet("xy-raw", "Raw XY", "X", &[0.0, 1.0, 2.0, 4.0], &[("Y", &[2.0, 4.0, 6.0, 8.0])]);

    let mut session = doc_session(
        "Lane 3 Edge Regressions",
        vec![ds_uneq, ds_srv_cr, ds_srv_1, ds_srv_3, ds_mv_multi_ep, ds_mv_n3, ds_mv_mi, ds_col_signed, ds_xy_raw],
    );

    // F32: Unequal-length integer FractionOfTotal.
    let fot_spec = AnalysisSpec::new(
        "fot-uneq-int",
        "col-uneq",
        AnalysisKind::FractionOfTotal(FractionOfTotalSpec {
            denominator: FractionDenominator::ColumnTotal,
            output_percent: true,
            ci_method: ProportionCiMethod::Wilson,
        }),
    )
    .expect("fot");
    let fot_sheet = exec_spec(&mut session, &fot_spec);
    let fot_rep = fetch_plain_reports(&mut session, "fot-uneq-int");
    check_universal_honesty("fot-uneq-int", &fot_sheet, &fot_rep, &mut violations);
    push_if_present(&mut violations, "fot-uneq-int", "methods", &fot_rep.methods_plain, "omitted on non-integer", "blank rows must not trigger F32");

    // F44: CompetingRisks custom SurvivalTable codes + both primary & competing-event CIFs.
    let cr_spec = AnalysisSpec::new("cr-custom-codes", "srv-cr", AnalysisKind::CompetingRisks(CompetingRisksSpec::default())).expect("cr");
    let cr_sheet = exec_spec(&mut session, &cr_spec);
    let cr_rep = fetch_plain_reports(&mut session, "cr-custom-codes");
    check_universal_honesty("cr-custom-codes", &cr_sheet, &cr_rep, &mut violations);
    push_if_missing(
        &mut violations,
        "cr-custom-codes",
        "methods",
        &cr_rep.methods_plain,
        "censored = 1, primary event = 2",
        "F44 SurvivalTable codes",
    );
    push_if_missing(&mut violations, "cr-custom-codes", "methods", &cr_rep.methods_plain, "primary- and competing-event CIFs", "F44 both CIFs");

    // F45 / F34: 1-cohort KM RMST, 3-cohort 99.9% KM clean alpha, multi-status paired endpoints KM.
    let km1 = AnalysisSpec::new(
        "km-1c-rmst",
        "srv-1",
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
            compute_rmst: true,
            rmst_horizon: Some(5.0),
            reference_group: None,
            display_metric: None,
        }),
    )
    .expect("km1");
    let km1_sheet = exec_spec(&mut session, &km1);
    let km1_rep = fetch_plain_reports(&mut session, "km-1c-rmst");
    check_universal_honesty("km-1c-rmst", &km1_sheet, &km1_rep, &mut violations);
    push_if_present(&mut violations, "km-1c-rmst", "methods", &km1_rep.methods_plain, "between-group RMST differences", "1-cohort RMST omits diff");

    let mut km3_999 = AnalysisSpec::new(
        "km-3c-999",
        "srv-3",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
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
    .expect("km3");
    km3_999.confidence_level = ConfidenceLevel::from_percent(99.9).expect("99.9");
    let km3_sheet = exec_spec(&mut session, &km3_999);
    let km3_rep = fetch_plain_reports(&mut session, "km-3c-999");
    check_universal_honesty("km-3c-999", &km3_sheet, &km3_rep, &mut violations);
    push_if_present(&mut violations, "km-3c-999", "methods", &km3_rep.methods_plain, "0.0009999", "F34 clean alpha on KM");

    let km_ep = AnalysisSpec::new(
        "km-multi-ep",
        "mv-ep",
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
            mv_status_columns: vec![1, 2, 3],
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )
    .expect("km_ep");
    let km_ep_sheet = exec_spec(&mut session, &km_ep);
    let km_ep_rep = fetch_plain_reports(&mut session, "km-multi-ep");
    check_universal_honesty("km-multi-ep", &km_ep_sheet, &km_ep_rep, &mut violations);
    push_if_present(
        &mut violations,
        "km-multi-ep",
        "methods",
        &km_ep_rep.methods_plain,
        "Fewer than three active cohorts",
        "F45 paired multi-status",
    );
    push_if_missing(&mut violations, "km-multi-ep", "methods", &km_ep_rep.methods_plain, "paired", "F45 must disclose paired endpoints");

    // F48: Clustering on n=3 skips 17-index consensus; Clustering with consensus_optimal_k + k_means_k=None discloses consensus criterion.
    let cl_n3 = AnalysisSpec::new(
        "cl-n3-skip",
        "mv-n3",
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: None,
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Ward,
            k_sweep_max: Some(5),
            consensus_optimal_k: true,
            kmeans_algorithm: KMeansAlgorithm::Lloyd,
            cluster_direction: ClusterDirection::Rows,
            cut_height: None,
            emit_anova_tab: true,
        }),
    )
    .expect("cl_n3");
    let cl_n3_sheet = exec_spec(&mut session, &cl_n3);
    let cl_n3_rep = fetch_plain_reports(&mut session, "cl-n3-skip");
    check_universal_honesty("cl-n3-skip", &cl_n3_sheet, &cl_n3_rep, &mut violations);
    push_if_missing(&mut violations, "cl-n3-skip", "methods", &cl_n3_rep.methods_plain, "skipped", "F48 skipped consensus on n=3");

    // F49: MultipleImputation with empty predictor_columns lists non-response predictors (never `on ()`).
    let mi_auto = AnalysisSpec::new(
        "mi-auto-preds",
        "mv-mi-auto",
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 3,
            max_iters: 3,
            seed: 9,
            response_column: Some(0),
            predictor_columns: Vec::new(),
        }),
    )
    .expect("mi_auto");
    let mi_sheet = exec_spec(&mut session, &mi_auto);
    let mi_rep = fetch_plain_reports(&mut session, "mi-auto-preds");
    check_universal_honesty("mi-auto-preds", &mi_sheet, &mi_rep, &mut violations);
    push_if_present(&mut violations, "mi-auto-preds", "methods", &mi_rep.methods_plain, "on ()", "F49 must not print empty predictor list");
    push_if_missing(&mut violations, "mi-auto-preds", "methods", &mi_rep.methods_plain, "PredA", "F49 must list resolved predictor PredA");

    // F50: DescriptiveStats with run_normality_battery=true, emit_qq_tabs=false emits normal-only Q-Q (not lognormal Q-Q).
    let desc_spec = AnalysisSpec::new(
        "desc-norm-qq-only",
        "col-sign",
        AnalysisKind::DescriptiveStats(DescriptiveSpec { run_normality_battery: true, emit_qq_tabs: false, ..Default::default() }),
    )
    .expect("desc");
    let desc_sheet = exec_spec(&mut session, &desc_spec);
    let desc_rep = fetch_plain_reports(&mut session, "desc-norm-qq-only");
    check_universal_honesty("desc-norm-qq-only", &desc_sheet, &desc_rep, &mut violations);
    push_if_missing(&mut violations, "desc-norm-qq-only", "methods", &desc_rep.methods_plain, "A normal Q-Q coordinate table", "F50 normal-only Q-Q");
    push_if_present(&mut violations, "desc-norm-qq-only", "methods", &desc_rep.methods_plain, "lognormal Q-Q", "F50 must not claim lognormal Q-Q");

    // F56: Transform::Math non-log zero_x_substitute + raw AsymmetricEndpoints no-op + RowStatistics Column scope + Simulate outliers.
    let math_rec = AnalysisSpec::new(
        "tr-math-rec-zero",
        "xy-raw",
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: Some(MathTransformPreset::Reciprocal),
            y_transform: None,
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: Some(0.1),
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::AsymmetricEndpoints,
        }),
    )
    .expect("math_rec");
    let math_sheet = exec_spec(&mut session, &math_rec);
    let math_rep = fetch_plain_reports(&mut session, "tr-math-rec-zero");
    check_universal_honesty("tr-math-rec-zero", &math_sheet, &math_rep, &mut violations);
    push_if_present(&mut violations, "tr-math-rec-zero", "methods", &math_rep.methods_plain, "prior to logarithmic", "F56 Reciprocal is not log");
    push_if_present(
        &mut violations,
        "tr-math-rec-zero",
        "methods",
        &math_rep.methods_plain,
        "asymmetric endpoints",
        "F56 raw table asymmetric CI no-op",
    );

    let row_col = AnalysisSpec::new(
        "row-col-scope",
        "col-sign",
        AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MeanSd, upper_percentile: None }),
    )
    .expect("row_col");
    let row_sheet = exec_spec(&mut session, &row_col);
    let row_rep = fetch_plain_reports(&mut session, "row-col-scope");
    check_universal_honesty("row-col-scope", &row_sheet, &row_rep, &mut violations);
    push_if_missing(&mut violations, "row-col-scope", "methods", &row_rep.methods_plain, "across selected columns", "F56 Column table RowStatistics");

    let sim_out = AnalysisSpec::new(
        "tr-sim-outliers",
        "col-sign",
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed: 5,
            row_count: 6,
            replicates: 1,
            x_min: 0.0,
            x_max: 1.0,
            equation_id: String::new(),
            parameters: Vec::new(),
            noise: SimulationNoise::None,
            simulation_mode: Some(SimulationMode::Column(ColumnSimulationSpec {
                column_means: vec![10.0, 20.0],
                within_sd: 1.0,
                outlier_fraction: 0.2,
                outlier_shift_sd: 5.0,
                ..Default::default()
            })),
        }),
    )
    .expect("sim_out");
    let sim_sheet = exec_spec(&mut session, &sim_out);
    let sim_rep = fetch_plain_reports(&mut session, "tr-sim-outliers");
    check_universal_honesty("tr-sim-outliers", &sim_sheet, &sim_rep, &mut violations);
    push_if_missing(&mut violations, "tr-sim-outliers", "methods", &sim_rep.methods_plain, "outlier contamination", "F56 Simulate outliers");

    // F38: Dirty scoped Kaplan-Meier with MultiplicityMethod::None must NOT claim Bonferroni!
    let mut dirty_km_doc = session.document().clone();
    let km_dirty_spec = AnalysisSpec::new(
        "km-dirty-scoped-none",
        "srv-3",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, control_column: Some(0), ..Default::default() },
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
    .expect("km_dirty");
    dirty_km_doc.add_result_sheet(curvebook_doc::ResultSheet::new(km_dirty_spec).expect("rs")).expect("add");
    let mut dirty_km_sess = Session::from_document(dirty_km_doc);
    let dirty_km_txt = exec_report(&mut dirty_km_sess, "km-dirty-scoped-none", "plain", "methods");
    push_if_missing(
        &mut violations,
        "km-dirty-scoped-none",
        "methods",
        &dirty_km_txt,
        "without multiplicity adjustment",
        "F38 scoped None unadjusted",
    );
    push_if_present(&mut violations, "km-dirty-scoped-none", "methods", &dirty_km_txt, "Bonferroni", "F38 scoped None must not claim Bonferroni");

    // F52: Covariance PCA with emit_extra_matrices=true names `centered data`, not `standardized data`.
    let pca_cov_ex = AnalysisSpec::new(
        "pca-cov-extra",
        "mv-mi-auto",
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: false,
            parallel_analysis_seed: None,
            pcr_outcome_column: None,
            retention_rule: PcaRetentionRule::SelectAll,
            emit_extra_matrices: true,
        }),
    )
    .expect("pca_cov_ex");
    let pca_ex_sheet = exec_spec(&mut session, &pca_cov_ex);
    let pca_ex_rep = fetch_plain_reports(&mut session, "pca-cov-extra");
    check_universal_honesty("pca-cov-extra", &pca_ex_sheet, &pca_ex_rep, &mut violations);
    push_if_missing(&mut violations, "pca-cov-extra", "methods", &pca_ex_rep.methods_plain, "centered data", "F52 cov PCA extra matrix label");
    push_if_present(
        &mut violations,
        "pca-cov-extra",
        "methods",
        &pca_ex_rep.methods_plain,
        "standardized data",
        "F52 cov PCA must not claim standardized",
    );

    assert_no_violations("honest_models_step5_lane3_edge_regressions", &violations);
}

#[test]
fn honest_models_round2_xy_pcr_mi_and_clustering_polish() {
    use curvebook_doc::{
        ClusterDirection, ClusterDistance, ClusterLinkage, KMeansAlgorithm, MultivariateSpec, PcaRetentionRule, ResultSheet, TableArchetype,
    };

    // XyTable with 3 numeric columns: 0 = "TimeX", 1 = "SignalY1", 2 = "SignalY2".
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let y1 = [2.1, 3.9, 6.2, 8.0, 10.1, 11.8, 14.2, 16.0, 18.1, 20.2];
    let y2 = [1.5, 4.2, 5.1, 8.8, 9.4, 12.6, 13.7, 16.8, 17.5, 21.0];
    let mut ds_xy = crate::common::xy_sheet("xy-mv-r2", "XY Multivar", "TimeX", &xs, &[("SignalY1", &y1), ("SignalY2", &y2)]);
    if let TableArchetype::Xy(xy) = &mut ds_xy.archetype {
        xy.data_sets[0].cells[2][0] = Cell::empty();
        xy.data_sets[1].cells[5][0] = Cell::empty();
    }
    let ds_xy_complete = crate::common::xy_sheet("xy-pcr-r2", "XY PCR", "TimeX", &xs, &[("SignalY1", &y1), ("SignalY2", &y2)]);

    // MultipleVariablesTable with a Label column and text Categorical column for MI auto-selection (UpToDate + Dirty).
    let ds_mv_mi = build_mv_sheet(
        "mv-mi-r2",
        "MV MI R2",
        &[
            ("SubjectID", Some(VariableRole::Label), (1..=10).map(|i| Cell::text(format!("S{i}"))).collect()),
            ("Cohort", Some(VariableRole::Categorical), (0..10).map(|i| Cell::text(if i % 2 == 0 { "A" } else { "B" })).collect()),
            (
                "Resp",
                Some(VariableRole::Continuous),
                y1.iter().enumerate().map(|(i, &v)| if i == 1 { Cell::empty() } else { Cell::number(v) }).collect(),
            ),
            (
                "FeatA",
                Some(VariableRole::Continuous),
                xs.iter().enumerate().map(|(i, &v)| if i == 4 { Cell::empty() } else { Cell::number(v) }).collect(),
            ),
            ("FeatB", Some(VariableRole::Continuous), y2.iter().map(|&v| Cell::number(v)).collect()),
        ],
    );

    let mut session = doc_session("Round2 Multivariate Guards", vec![ds_xy, ds_xy_complete, ds_mv_mi]);
    let mut violations = Vec::new();

    // F68b: PCR on XyTable with pcr_outcome_column = Some(2) (`SignalY2`, 0=X, 1=Y1, 2=Y2) must name `SignalY2`, NOT `Column 3`!
    let pcr_spec = AnalysisSpec::new(
        "pcr-xy-r2",
        "xy-pcr-r2",
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: None,
            pcr_outcome_column: Some(2),
            retention_rule: PcaRetentionRule::FixedCount(2),
            emit_extra_matrices: false,
        }),
    )
    .expect("pcr spec");
    let pcr_sheet = exec_spec(&mut session, &pcr_spec);
    let pcr_rep = fetch_plain_reports(&mut session, "pcr-xy-r2");
    check_universal_honesty("pcr-xy-r2", &pcr_sheet, &pcr_rep, &mut violations);
    for (scope, txt) in [("full", methods_prose_only(&pcr_rep.full_plain)), ("methods", pcr_rep.methods_plain.as_str())] {
        push_if_missing(&mut violations, "pcr-xy-r2", scope, txt, "SignalY2", "F68b Xy PCR must name outcome SignalY2");
        push_if_present(&mut violations, "pcr-xy-r2", scope, txt, "Column 3", "F68b Xy PCR must not fall back to off-by-one Column 3");
    }

    // F68c (XyTable): MI on XyTable with response_column = Some(2) (`SignalY2`) and predictor_columns = [] -> models SignalY2 on (TimeX, SignalY1)!
    let mi_xy_spec = AnalysisSpec::new(
        "mi-xy-r2",
        "xy-mv-r2",
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 3,
            max_iters: 3,
            seed: 17,
            response_column: Some(2),
            predictor_columns: Vec::new(),
        }),
    )
    .expect("mi xy spec");
    let mi_xy_sheet = exec_spec(&mut session, &mi_xy_spec);
    let mi_xy_rep = fetch_plain_reports(&mut session, "mi-xy-r2");
    check_universal_honesty("mi-xy-r2", &mi_xy_sheet, &mi_xy_rep, &mut violations);
    for (scope, txt) in [("full", methods_prose_only(&mi_xy_rep.full_plain)), ("methods", mi_xy_rep.methods_plain.as_str())] {
        push_if_missing(
            &mut violations,
            "mi-xy-r2",
            scope,
            txt,
            "modeled SignalY2 on (TimeX, SignalY1)",
            "F68c Xy MI must name SignalY2 on (TimeX, SignalY1)",
        );
    }

    // F68c (MultipleVariablesTable, UpToDate AND Dirty): auto-selected MI must exclude `SubjectID` (Label) and text `Cohort`!
    let mi_mv_spec = AnalysisSpec::new(
        "mi-mv-r2",
        "mv-mi-r2",
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 3,
            max_iters: 3,
            seed: 19,
            response_column: Some(2),
            predictor_columns: Vec::new(),
        }),
    )
    .expect("mi mv spec");
    let mi_mv_sheet = exec_spec(&mut session, &mi_mv_spec);
    let mi_mv_rep = fetch_plain_reports(&mut session, "mi-mv-r2");
    check_universal_honesty("mi-mv-r2", &mi_mv_sheet, &mi_mv_rep, &mut violations);
    for (scope, txt) in [("full", methods_prose_only(&mi_mv_rep.full_plain)), ("methods", mi_mv_rep.methods_plain.as_str())] {
        push_if_missing(&mut violations, "mi-mv-r2", scope, txt, "modeled Resp on (FeatA, FeatB)", "F68c MV MI must list numeric predictors only");
        push_if_present(&mut violations, "mi-mv-r2", scope, txt, "SubjectID", "F68c MV MI must exclude Label column");
        push_if_present(&mut violations, "mi-mv-r2", scope, txt, "Cohort", "F68c MV MI must exclude text Categorical column");
    }

    let mut dirty_mi_doc = session.document().clone();
    let mi_dirty_spec = AnalysisSpec::new("mi-mv-r2-dirty", "mv-mi-r2", mi_mv_spec.kind.clone()).expect("dirty spec");
    dirty_mi_doc.add_result_sheet(ResultSheet::new(mi_dirty_spec).expect("rs")).expect("add");
    let mut dirty_mi_sess = Session::from_document(dirty_mi_doc);
    let mi_dirty_txt = exec_report(&mut dirty_mi_sess, "mi-mv-r2-dirty", "plain", "methods");
    push_if_missing(
        &mut violations,
        "mi-mv-r2-dirty",
        "methods",
        &mi_dirty_txt,
        "modeled Resp on (FeatA, FeatB)",
        "F68c Dirty MV MI must filter Label/text",
    );
    push_if_present(&mut violations, "mi-mv-r2-dirty", "methods", &mi_dirty_txt, "SubjectID", "F68c Dirty MV MI must exclude Label");

    // F80c: Non-Euclidean (Manhattan) biclustering avoids "WCSS" and discloses column z-standardization!
    let clust_spec = AnalysisSpec::new(
        "clust-r2-manh-both",
        "xy-pcr-r2",
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(2),
            distance: ClusterDistance::Manhattan,
            linkage: ClusterLinkage::Complete,
            k_sweep_max: Some(4),
            consensus_optimal_k: false,
            kmeans_algorithm: KMeansAlgorithm::Lloyd,
            cluster_direction: ClusterDirection::Both,
            cut_height: None,
            emit_anova_tab: false,
        }),
    )
    .expect("clust spec");
    let clust_sheet = exec_spec(&mut session, &clust_spec);
    let clust_rep = fetch_plain_reports(&mut session, "clust-r2-manh-both");
    check_universal_honesty("clust-r2-manh-both", &clust_sheet, &clust_rep, &mut violations);
    for (scope, txt) in [("full", methods_prose_only(&clust_rep.full_plain)), ("methods", clust_rep.methods_plain.as_str())] {
        push_if_present(&mut violations, "clust-r2-manh-both", scope, txt, "WCSS", "F80c Manhattan clustering must not claim Euclidean WCSS");
        push_if_missing(
            &mut violations,
            "clust-r2-manh-both",
            scope,
            txt,
            "within-cluster dissimilarity",
            "F80c Manhattan clustering must name within-cluster dissimilarity",
        );
        push_if_missing(
            &mut violations,
            "clust-r2-manh-both",
            scope,
            txt,
            "z-standardizing",
            "F80c biclustering must disclose column z-standardization",
        );
    }

    assert_no_violations("honest_models_round2_xy_pcr_mi_and_clustering_polish", &violations);
}
