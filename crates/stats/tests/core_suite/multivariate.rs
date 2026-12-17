//! Correlation (exact Hotelling r, Kendall), PCA (Horn PA, scaling), hierarchical/K-means clustering,
//! and multiple imputation (Rubin pooling) tests.

use crate::common::{assert_close, cell_p, mv_num_sheet, mv_opt_sheet, presum_col_sheet, run_kind, scalar, tab_by_id};
use curvebook_doc::{
    AnalysisKind, Cell, ClusterDistance, ClusterLinkage, DataSheet, MultivariateSpec, ResultCell, SubcolumnMode, TableArchetype, XColumnMode, XyTable,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{chi2_pdf, nct_cdf, nct_sf, student_t_isf, student_t_two_sided_isf};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::quad::gauss_legendre_32;
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::SummaryMoments;
use curvebook_stats::StatsError;
use curvebook_stats::multivariate::{
    LinkageMethod, MAX_CLUSTERING_N, MultipleImputationConfig, cophenetic_correlation, cophenetic_distance_matrix, correlation_matrix,
    cut_dendrogram, hierarchical_clustering, hierarchical_clustering_with_metrics, kendall_tau_b, kmeans_pp, kmeans_pp_with_distance,
    mice_predictive_mean_matching, pairwise_distance_matrix, pairwise_distance_value, pca_analysis, rubin_pool_estimates, spearman_correlation,
};
use curvebook_stats::power::{
    CorrelationPowerMethod, OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily, TailMode, solve_power,
};
use curvebook_testkit::assert_approx_eq;

#[test]
fn audit_39_87_91_92_113_multivariate_corr_pca_clustering_and_mi() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Undefined correlations unavailable & excluded from BH FDR (#39) + Spearman/Kendall error contexts (FA-SEC06-11).
    let (a, b, k, d) = (
        [Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0)],
        [Some(2.0), Some(1.0), Some(4.0), Some(3.0), Some(6.0)],
        [Some(7.0); 5],
        [Some(1.0), Some(3.0), None, None, None],
    );
    let cm4 = correlation_matrix(&[("A", &a), ("B", &b), ("K", &k), ("D", &d)], false).unwrap();
    assert_close(cm4.fdr_q_matrix[0][1], cm4.p_matrix[0][1], 1e-12, "q==p excluding undef");
    for (i, j) in [(0, 2), (1, 2), (0, 3), (1, 3), (2, 3)] {
        assert!(cm4.r_matrix[i][j].is_nan() && cm4.p_matrix[i][j].is_nan() && cm4.fdr_q_matrix[i][j].is_nan());
    }
    let r_cm = run_kind(
        &mv_opt_sheet("cm", &[("A", &a), ("B", &b), ("C", &k), ("D", &d)]),
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }),
    )
    .unwrap();
    assert!(matches!(tab_by_id(&r_cm, "corr-matrix-r").rows[0][2], ResultCell::Empty));
    assert_close(cell_p(&tab_by_id(&r_cm, "corr-matrix-fdr").rows[0][1]), cell_p(&tab_by_id(&r_cm, "corr-matrix-p").rows[0][1]), 1e-12, "sheet q==p");
    assert!(matches!(
        spearman_correlation(&[1.0, 2.0], &[2.0, 3.0]),
        Err(StatsError::InsufficientSampleSize { context: "Spearman correlation", required: 3, actual: 2 })
    ));
    assert!(matches!(
        kendall_tau_b(&[1.0, 2.0], &[2.0, 3.0]),
        Err(StatsError::InsufficientSampleSize { context: "Kendall tau-b correlation", required: 3, actual: 2 })
    ));

    // 2. Rubin zero-variance (#87), MI bounds (#113), & 1-var ABB coverage (#91).
    let p0 = rubin_pool_estimates("C", &[5.0; 3], &[0.0; 3], Some(9.0), conf).unwrap();
    assert!(p0.t_statistic.is_nan() && p0.p_value.is_nan() && p0.ci.0.is_nan());
    let cmi_sh = mv_opt_sheet("cmi", &[("C", &[Some(5.0), Some(5.0), None, Some(5.0), None, Some(5.0)])]);
    let r_cmi = run_kind(
        &cmi_sh,
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 4,
            max_iters: 3,
            seed: 1,
            response_column: None,
            predictor_columns: vec![],
        }),
    )
    .unwrap();
    assert!(matches!(tab_by_id(&r_cmi, "mi-pooled-means").rows[0][5], ResultCell::Empty));
    let mi_cols = vec![vec![Some(1.0), Some(2.0), Some(3.0), None, Some(5.0)]];
    for bad_m in [0, 1, 51, 200] {
        assert!(matches!(
            mice_predictive_mean_matching(
                &["X".into()],
                &mi_cols,
                &MultipleImputationConfig { imputations_m: bad_m, max_iters: 5, ..Default::default() }
            ),
            Err(StatsError::InvalidParameter { name: "imputations_m", .. })
        ));
    }
    for bad_it in [0, 101, 500] {
        assert!(matches!(
            mice_predictive_mean_matching(
                &["X".into()],
                &mi_cols,
                &MultipleImputationConfig { imputations_m: 5, max_iters: bad_it, ..Default::default() }
            ),
            Err(StatsError::InvalidParameter { name: "max_iters", .. })
        ));
    }
    let mut rng_mi = DeterministicRng::from_seed(0x91_CAFE);
    let mut covered = 0_usize;
    for trial in 0..250_usize {
        let col: Vec<Option<f64>> = (0..40).map(|r| if r < 20 { Some(10.0 + 3.0 * rng_mi.standard_normal()) } else { None }).collect();
        let res = mice_predictive_mean_matching(
            &["Y".into()],
            &[col],
            &MultipleImputationConfig {
                imputations_m: 10,
                max_iters: 1,
                seed: 5000 + trial as u64,
                response_col: None,
                predictor_cols: vec![],
                confidence: conf,
            },
        )
        .unwrap();
        covered += usize::from(res.pooled_means[0].ci.0 <= 10.0 && 10.0 <= res.pooled_means[0].ci.1);
    }
    assert!((0.91..=0.985).contains(&(covered as f64 / 250.0)));
}
#[test]
fn audit_fa_sec06_02_multivariate_presummarized_xy_parity_and_horn_pa() {
    // 3. Multivariate pre-summarized guards & XY RawReplicates parity (FA-SEC06-02).
    let mv_specs = [
        MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None },
        MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: None,
            pcr_outcome_column: None,
            retention_rule: Default::default(),
            emit_extra_matrices: false,
        },
        MultivariateSpec::Clustering {
            k_means_k: Some(2),
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Ward,
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        },
        MultivariateSpec::MultipleImputation { imputations_m: 3, max_iters: 5, seed: 42, response_column: None, predictor_columns: vec![] },
    ];
    let col_pre = presum_col_sheet(
        "cpre",
        SubcolumnMode::MeanSdN,
        &[("G0", &[&[10.0, 1.5, 5.0], &[12.0, 1.8, 5.0]]), ("G1", &[&[13.0, 1.5, 5.0], &[15.0, 1.8, 5.0]])],
    );
    let mut xy_px = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN }, SubcolumnMode::Single, 2, 5).unwrap();
    for r in 0..5 {
        xy_px.set_x_subcell(r, 0, Cell::number((r + 1) as f64)).unwrap();
        xy_px.set_x_subcell(r, 1, Cell::number(0.5)).unwrap();
        xy_px.set_x_subcell(r, 2, Cell::number(3.0)).unwrap();
        (xy_px.data_sets[0].cells[r][0], xy_px.data_sets[1].cells[r][0]) = (Cell::number(2.0 * r as f64 + 1.0), Cell::number(3.0 * r as f64 + 2.0));
    }
    let sh_xy_px = DataSheet::new("xypx", "XYPX", TableArchetype::Xy(xy_px)).unwrap();
    for sh in [&col_pre, &sh_xy_px] {
        for ms in &mv_specs {
            assert!(matches!(run_kind(sh, AnalysisKind::Multivariate(ms.clone())), Err(StatsError::RequiresRawReplicates)));
        }
    }
    let mut xy_r = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 5).unwrap();
    let mut xy_f = XyTable::new(SubcolumnMode::Single, 2, 15).unwrap();
    for r in 0..5 {
        let xv = (r + 1) as f64;
        xy_r.set_x_cell(r, Cell::number(xv)).unwrap();
        let (y1, y2) = ([xv, 10.0 * xv + 1.0, -5.0 * xv + 3.0], [2.0 * xv + 0.5, 4.0 * xv - 1.0, 0.5 * xv + 8.0]);
        for s in 0..3 {
            (xy_r.data_sets[0].cells[r][s], xy_r.data_sets[1].cells[r][s]) = (Cell::number(y1[s]), Cell::number(y2[s]));
            xy_f.set_x_cell(r * 3 + s, Cell::number(xv)).unwrap();
            (xy_f.data_sets[0].cells[r * 3 + s][0], xy_f.data_sets[1].cells[r * 3 + s][0]) = (Cell::number(y1[s]), Cell::number(y2[s]));
        }
    }
    let (sh_r, sh_f) =
        (DataSheet::new("xyr2", "R", TableArchetype::Xy(xy_r)).unwrap(), DataSheet::new("xyf2", "F", TableArchetype::Xy(xy_f)).unwrap());
    for ms in &mv_specs {
        let (rr, rf) =
            (run_kind(&sh_r, AnalysisKind::Multivariate(ms.clone())).unwrap(), run_kind(&sh_f, AnalysisKind::Multivariate(ms.clone())).unwrap());
        assert_eq!(rr.scalars, rf.scalars);
        assert_eq!(rr.tabs[0].rows, rf.tabs[0].rows);
    }

    // 4. Horn PA covariance scale invariance (RV-27) & PCA zero-variance + deterministic signs (RV-33).
    let mut rng_pa = DeterministicRng::from_seed(1965);
    let mut pa_raw = Vec::with_capacity(30 * 6);
    for _ in 0..30 {
        let (f1, f2) = (2.5 * rng_pa.standard_normal(), 1.8 * rng_pa.standard_normal());
        pa_raw.extend_from_slice(&[
            f1 + 0.25 * rng_pa.standard_normal(),
            0.9 * f1 + 0.25 * rng_pa.standard_normal(),
            -1.1 * f1 + 0.25 * rng_pa.standard_normal(),
            f2 + 0.25 * rng_pa.standard_normal(),
            0.85 * f2 + 0.25 * rng_pa.standard_normal(),
            -0.95 * f2 + 0.25 * rng_pa.standard_normal(),
        ]);
    }
    let lbl6: Vec<String> = (1..=6).map(|i| format!("V{i}")).collect();
    let pca1 = pca_analysis(&DenseMatrix::from_row_major(30, 6, pa_raw.clone()).unwrap(), &lbl6, false, Some(4242)).unwrap();
    let pca100 =
        pca_analysis(&DenseMatrix::from_row_major(30, 6, pa_raw.iter().map(|&v| v * 100.0).collect()).unwrap(), &lbl6, false, Some(4242)).unwrap();
    assert_eq!((pca1.parallel_analysis_components, pca100.parallel_analysis_components), (Some(2), Some(2)));
    assert_close(
        pca100.parallel_analysis_thresholds.as_ref().unwrap()[0] / pca1.parallel_analysis_thresholds.as_ref().unwrap()[0],
        10_000.0,
        1e-6,
        "PA scale^2",
    );

    let c_rows = [[1.0, 5.0, 2.1], [2.0, 5.0, 3.9], [3.0, 5.0, 6.2], [4.0, 5.0, 8.1], [5.0, 5.0, 9.8]];
    let m_c = DenseMatrix::from_row_major(5, 3, c_rows.iter().flatten().copied().collect()).unwrap();
    assert!(matches!(pca_analysis(&m_c, &["V1".into(), "V2".into(), "V3".into()], true, None), Err(StatsError::ZeroVariance { .. })));
    let p_cov = pca_analysis(&m_c, &["V1".into(), "V2".into(), "V3".into()], false, None).unwrap();
    let exp_tr = SummaryMoments::from_slice(&[1.0, 2.0, 3.0, 4.0, 5.0]).unwrap().sample_variance().unwrap()
        + SummaryMoments::from_slice(&[2.1, 3.9, 6.2, 8.1, 9.8]).unwrap().sample_variance().unwrap();
    assert_close(p_cov.eigenvalues.iter().sum(), exp_tr, 1e-12, "cov PCA trace");
    let pos_r = [[-2.5, -1.8, 3.1], [-1.9, -2.2, 2.4], [-0.8, -0.5, 1.1], [0.7, 0.9, -0.8], [1.8, 2.1, -2.6], [2.7, 1.5, -3.2]];
    let p_pos = pca_analysis(
        &DenseMatrix::from_row_major(6, 3, pos_r.iter().flatten().copied().collect()).unwrap(),
        &["V1".into(), "V2".into(), "V3".into()],
        true,
        None,
    )
    .unwrap();
    let p_neg = pca_analysis(
        &DenseMatrix::from_row_major(6, 3, pos_r.iter().flatten().map(|&v| -v).collect()).unwrap(),
        &["V1".into(), "V2".into(), "V3".into()],
        true,
        None,
    )
    .unwrap();
    for j in 0..3 {
        assert_close(p_pos.loadings[0][j], p_neg.loadings[0][j], 1e-12, "PCA loading sign inv");
        assert_close(p_pos.scores[0][j], -p_neg.scores[0][j], 1e-12, "PCA score sign eqv");
    }

    // 5. Clustering: k-means distinct cap / empty repair / tie-break (#92) + 7 R hclust oracles + MAX_CLUSTERING_N + n=550 tab cap (R2-S02-16).
    let dup = vec![vec![0.0, 0.0], vec![0.0, 0.0], vec![0.0, 0.0], vec![0.0, 0.0], vec![5.0, 5.0], vec![5.0, 5.0], vec![5.0, 5.0], vec![5.0, 5.0]];
    for kb in [3, 4] {
        assert!(matches!(kmeans_pp(&dup, kb, 7), Err(StatsError::InvalidParameter { name: "k_means_k", .. })));
    }
    let sh_dup = mv_num_sheet("kmd", &[("X", &[0.0, 0.0, 0.0, 0.0, 5.0, 5.0, 5.0, 5.0]), ("Y", &[0.0, 0.0, 0.0, 0.0, 5.0, 5.0, 5.0, 5.0])]);
    assert_eq!(
        scalar(
            &run_kind(
                &sh_dup,
                AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                    k_means_k: None,
                    distance: ClusterDistance::Euclidean,
                    linkage: ClusterLinkage::Ward,
                    k_sweep_max: None,
                    consensus_optimal_k: false,
                    kmeans_algorithm: Default::default(),
                    cluster_direction: Default::default(),
                    cut_height: None,
                    emit_anova_tab: false,
                })
            )
            .unwrap(),
            "Clusters (k)"
        ),
        2.0
    );
    let skewed = vec![vec![0.0, 0.0], vec![0.01, 0.0], vec![1.0, 0.0], vec![100.0, 0.0], vec![1000.0, 0.0]];
    for dist in [ClusterDistance::Euclidean, ClusterDistance::Manhattan] {
        for seed in 0..8 {
            let km = kmeans_pp_with_distance(&skewed, 4, dist, seed).unwrap();
            assert!((0..4).all(|c| km.assignments.contains(&c)));
        }
    }

    let hrows = vec![vec![0.0, 0.1], vec![0.2, 0.0], vec![5.0, 5.1], vec![5.3, 4.9], vec![2.0, 2.5], vec![2.2, 2.1], vec![8.0, 8.2], vec![8.4, 7.8]];
    let dmat = pairwise_distance_matrix(&hrows, ClusterDistance::Euclidean).unwrap();
    for (link, exp_r, exp_h) in [
        (
            ClusterLinkage::Single,
            0.737_496_810_905_61,
            [0.22360679775, 0.360555127546, 0.4472135955, 0.565685424949, 2.9, 3.96988664826, 4.24499705536],
        ),
        (
            ClusterLinkage::Complete,
            0.804_033_950_247_816,
            [0.22360679775, 0.360555127546, 0.4472135955, 0.565685424949, 3.12409987036, 4.34165866922, 11.3951744173],
        ),
        (
            ClusterLinkage::Upgma,
            0.813_323_509_880_609,
            [0.22360679775, 0.360555127546, 0.4472135955, 0.565685424949, 3.01947449499, 4.29109694192, 7.71674937249],
        ),
        (
            ClusterLinkage::Wpgma,
            0.813_323_509_880_609,
            [0.22360679775, 0.360555127546, 0.4472135955, 0.565685424949, 3.01947449499, 4.29109694192, 7.71674937249],
        ),
        (
            ClusterLinkage::Ward,
            0.805_636_760_560_721,
            [0.22360679775, 0.360555127546, 0.4472135955, 0.565685424949, 4.25734659148, 6.05020660804, 15.4189818081],
        ),
        (
            ClusterLinkage::Centroid,
            0.813_322_928_679_129_5,
            [0.22360679775, 0.360555127546, 0.4472135955, 0.565685424949, 3.0103986447, 4.27814212013, 7.70949090407],
        ),
        (
            ClusterLinkage::Median,
            0.813_322_928_679_129_5,
            [0.22360679775, 0.360555127546, 0.4472135955, 0.565685424949, 3.0103986447, 4.27814212013, 7.70949090407],
        ),
    ] {
        let m = hierarchical_clustering_with_metrics(&hrows, ClusterDistance::Euclidean, link).unwrap();
        let rc = cophenetic_correlation(&dmat, &cophenetic_distance_matrix(8, &m).unwrap()).unwrap();
        assert_close(rc, exp_r, 1e-10, "cophenetic r");
        for (i, (step, &eh)) in m.iter().zip(&exp_h).enumerate() {
            assert_close(step.distance, eh, 1e-9, &format!("{link:?}[{i}]"));
        }
        let cut = cut_dendrogram(8, &m, 4).unwrap();
        assert!(cut[0] == cut[1] && cut[2] == cut[3] && cut[4] == cut[5] && cut[6] == cut[7]);
    }
    let km_m = kmeans_pp_with_distance(&hrows, 4, ClusterDistance::Manhattan, 7).unwrap();
    let l1: f64 = hrows.iter().zip(&km_m.assignments).map(|(r, &c)| (r[0] - km_m.centroids[c][0]).abs() + (r[1] - km_m.centroids[c][1]).abs()).sum();
    assert_close(km_m.wcss, l1, 1e-12, "Manhattan L1 WCSS");
    assert!(matches!(
        pairwise_distance_matrix(&vec![vec![1.0, 2.0]; MAX_CLUSTERING_N + 1], ClusterDistance::Euclidean),
        Err(StatsError::InvalidParameter { name: "clustering_n", .. })
    ));
    let x550: Vec<f64> = (0..550).map(|i| (i % 3) as f64 * 10.0 + ((i % 7) as f64) * 0.1).collect();
    let y550: Vec<f64> = (0..550).map(|i| (i % 3) as f64 * 10.0 + ((i % 5) as f64) * 0.1).collect();
    let r550 = run_kind(
        &mv_num_sheet("c550", &[("X", &x550), ("Y", &y550)]),
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: None,
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Ward,
            k_sweep_max: Some(100),
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )
    .unwrap();
    assert!(scalar(&r550, "cophenetic_r").is_finite() && !r550.tabs.iter().any(|t| t.id == "clustering-distance-matrix"));
}
#[test]
fn audit_aud05_multivariate_clustering_rubin_kendall_and_pca_scale() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // AUD-05-12 (Murtagh & Legendre 2014): Regular tetrahedron UPGMA & Ward topological sort & monotonic merge heights.
    let s3 = 3.0_f64.sqrt();
    for (side, leg, doc, id) in
        [(0.7, LinkageMethod::Average, ClusterLinkage::Upgma, "tet-upgma"), (1.7, LinkageMethod::WardD2, ClusterLinkage::Ward, "tet-ward")]
    {
        let pts = vec![
            vec![0.0, 0.0, 0.0],
            vec![side, 0.0, 0.0],
            vec![0.5 * side, 0.5 * side * s3, 0.0],
            vec![0.5 * side, side * s3 / 6.0, side * (2.0_f64 / 3.0).sqrt()],
        ];
        let merges = hierarchical_clustering(&pts, leg).unwrap();
        assert_eq!(merges.len(), 3);
        for (step, m) in merges.iter().enumerate() {
            assert!(m.left < 0 || (m.left as usize) < step);
            assert!(m.right < 0 || (m.right as usize) < step);
        }
        assert!(merges.windows(2).all(|w| w[0].distance <= w[1].distance));
        let coph = cophenetic_distance_matrix(4, &merges).unwrap();
        for i in 0..4 {
            for j in (i + 1)..4 {
                assert_close(coph[i][j], side, 1e-12, id);
            }
        }
        for k in 1..=4 {
            assert_eq!(cut_dendrogram(4, &merges, k).unwrap().len(), 4);
        }
        let sh = mv_num_sheet(
            id,
            &[
                ("X", &[pts[0][0], pts[1][0], pts[2][0], pts[3][0]]),
                ("Y", &[pts[0][1], pts[1][1], pts[2][1], pts[3][1]]),
                ("Z", &[pts[0][2], pts[1][2], pts[2][2], pts[3][2]]),
            ],
        );
        let rs = run_kind(
            &sh,
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: Some(2),
                distance: ClusterDistance::Euclidean,
                linkage: doc,
                k_sweep_max: None,
                consensus_optimal_k: false,
                kmeans_algorithm: Default::default(),
                cluster_direction: Default::default(),
                cut_height: None,
                emit_anova_tab: false,
            }),
        )
        .unwrap();
        assert!(rs.tabs.iter().any(|t| t.id == "hierarchical-dendrogram"));
    }

    // AUD-05-38: kmeans_pp & kmeans_pp_with_distance enforce MAX_CLUSTERING_N; valid small sample silhouette > 0.99.
    let n_over = MAX_CLUSTERING_N + 1;
    let over: Vec<Vec<f64>> =
        (0..n_over).map(|i| if i < n_over / 2 { vec![i as f64 * 1e-4, 0.0] } else { vec![100.0 + i as f64 * 1e-4, 100.0] }).collect();
    assert!(matches!(kmeans_pp(&over, 2, 42), Err(StatsError::InvalidParameter { name: "clustering_n", value }) if value == n_over as f64));
    assert!(matches!(
        kmeans_pp_with_distance(&over, 2, ClusterDistance::Euclidean, 42),
        Err(StatsError::InvalidParameter { name: "clustering_n", value }) if value == n_over as f64
    ));
    let small: Vec<Vec<f64>> = (0..10).map(|i| vec![i as f64 * 0.01, 0.0]).chain((0..10).map(|i| vec![100.0 + i as f64 * 0.01, 100.0])).collect();
    assert!(kmeans_pp(&small, 2, 42).unwrap().mean_silhouette > 0.99);

    // AUD-05-39 & AUD-05-60 Part 3 (Rubin 1987; Barnard & Rubin 1999): Zero/tiny within-variance pooling & lambda identity.
    let rz = rubin_pool_estimates("p", &[1.0, 2.0, 3.0], &[0.0; 3], Some(20.0), conf).unwrap();
    let (exp_se, exp_tc) = ((4.0_f64 / 3.0).sqrt(), student_t_two_sided_isf(0.05, 2.0).unwrap());
    assert!(rz.riv.is_infinite() && rz.riv.is_sign_positive() && rz.p_value.is_finite() && rz.p_value > 0.0 && rz.p_value < 1.0);
    assert_close(rz.lambda, 1.0, 1e-15, "rubin u=0 lambda");
    assert_close(rz.fmi, 1.0, 1e-15, "rubin u=0 fmi");
    assert_close(rz.df, 2.0, 1e-12, "rubin u=0 df");
    assert_close(rz.pooled_se, exp_se, 1e-14, "rubin u=0 se");
    assert_close(rz.ci.0, 2.0 - exp_tc * exp_se, 1e-12, "rubin u=0 ci lo");
    assert_close(rz.ci.1, 2.0 + exp_tc * exp_se, 1e-12, "rubin u=0 ci hi");
    let rcap = rubin_pool_estimates("p", &[1.0, 2.0, 3.0, 4.0, 5.0], &[0.0; 5], Some(2.5), conf).unwrap();
    assert_close(rcap.df, 2.5, 1e-12, "rubin vc cap");
    assert!(rcap.ci.0.is_finite() && rcap.ci.1.is_finite());
    let rtiny = rubin_pool_estimates("t", &[1.0, 2.0, 3.0], &[1e-14; 3], Some(20.0), conf).unwrap();
    assert!(
        (1.999_999..=2.000_001).contains(&rtiny.df) && rtiny.ci.0.is_finite() && rtiny.ci.1.is_finite() && rtiny.riv.is_finite() && rtiny.riv > 1e12
    );
    assert!(rubin_pool_estimates("s", &[1.0, 2.0, 3.0], &[1e-8; 3], Some(20.0), conf).unwrap().p_value.is_finite());
    let rn = rubin_pool_estimates("Slope", &[1.80, 2.05, 1.95, 2.20, 2.00], &[0.04, 0.05, 0.045, 0.06, 0.055], Some(30.0), conf).unwrap();
    assert_close(rn.lambda, 1.2 * rn.between_variance / rn.total_variance, 1e-14, "lambda=(1+1/m)B/T");
    assert_close(rn.lambda, rn.riv / (1.0 + rn.riv), 1e-14, "lambda=r/(1+r)");
    assert!((rn.fmi - rn.lambda).abs() > 1e-3);

    // AUD-05-47 (Kendall 1945): Sign-based tau-b immune to dx*dy underflow & wide-span overflow.
    assert_close(kendall_tau_b(&[1e-200, 2e-200, 3e-200, 4e-200], &[1e-200, 2e-200, 3e-200, 4e-200]).unwrap().r, 1.0, 1e-15, "kendall tiny+");
    assert_close(kendall_tau_b(&[1e-200, 2e-200, 3e-200, 4e-200], &[4e-200, 3e-200, 2e-200, 1e-200]).unwrap().r, -1.0, 1e-15, "kendall tiny-");
    assert_close(kendall_tau_b(&[-1e308, 0.0, 1e308], &[-1e308, 0.0, 1e308]).unwrap().r, 1.0, 1e-15, "kendall wide");

    // AUD-05-48 (Jolliffe 2002): Unstandardized PCA at 1e-16 preserves variance proportions; constant matrix -> ZeroVariance.
    let base_flat = vec![
        1.0, 2.0, 0.5, 2.0, 4.1, 0.9, 3.0, 5.8, 1.6, 4.0, 8.2, 2.1, 5.0, 9.9, 2.4, 6.0, 12.1, 3.2, 7.0, 13.8, 3.5, 8.0, 16.2, 4.1, 9.0, 17.9, 4.4,
        10.0, 20.1, 5.0,
    ];
    let tiny_flat: Vec<f64> = base_flat.iter().map(|&v| v * 1e-16).collect();
    let v_lbls = ["V1".into(), "V2".into(), "V3".into()];
    let (pb, pt) = (
        pca_analysis(&DenseMatrix::from_row_major(10, 3, base_flat).unwrap(), &v_lbls, false, None).unwrap(),
        pca_analysis(&DenseMatrix::from_row_major(10, 3, tiny_flat).unwrap(), &v_lbls, false, None).unwrap(),
    );
    assert_close(pt.variance_proportion.iter().sum(), 1.0, 1e-12, "tiny PCA sum");
    assert!(pt.kaiser_components == pb.kaiser_components && pt.kaiser_components >= 1);
    for (vt, vb) in pt.variance_proportion.iter().zip(&pb.variance_proportion) {
        assert_close(*vt, *vb, 1e-12, "tiny PCA prop");
    }
    assert!(matches!(
        pca_analysis(&DenseMatrix::from_row_major(5, 2, vec![3.0; 10]).unwrap(), &["A".into(), "B".into()], false, None),
        Err(StatsError::ZeroVariance { .. })
    ));
}
#[test]
fn correlation_exact_hotelling_r_oracles_two_sided_and_one_sided() {
    let oracles =
        curvebook_testkit::oracle::CaseFile::from_json_str("multivariate_hotelling_r.json", include_str!("../oracles/multivariate_hotelling_r.json"))
            .unwrap();
    // Exact unconditional bivariate-normal distribution of sample correlation r
    // (Fisher 1915, Biometrika 10:507-521; Hotelling 1953, JRSS-B 15:193-232; Anderson 2003, Ch. 4).
    // Verified independently by both Hotelling hypergeometric PDF quadrature and chi^2_{n-1} mixture of nct(df=n-2).
    let cases = [
        (84.0, 0.3, 0.05, TailMode::TwoSided, "n84_r03_a05_two"),
        (84.0, 0.3, 0.05, TailMode::OneSided(OneSidedDirection::Greater), "n84_r03_a05_gt"),
        (84.0, -0.3, 0.05, TailMode::OneSided(OneSidedDirection::Greater), "n84_rm03_a05_gt"),
        (20.0, 0.5, 0.05, TailMode::TwoSided, "n20_r05_a05_two"),
        (50.0, 0.4, 0.01, TailMode::TwoSided, "n50_r04_a01_two"),
        (10.0, 0.6, 0.05, TailMode::TwoSided, "n10_r06_a05_two"),
    ];
    for (n, r, alpha, tail_mode, name) in cases {
        let mut req = PowerAnalysisRequest::correlation(r, alpha, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
        req.solve_target = PowerSolveTarget::Power;
        req.tail_mode = tail_mode;
        req.sample_size = Some(n);
        let res = solve_power(&req).unwrap();
        oracles.assert_assertion("hotelling_exact_r_power_and_sample_size", name, res.achieved_power);
    }

    // Solve sample size at rho=0.3, alpha=0.05, target power=0.80: continuous_n = 83.9292074693, n = 84.
    let n_res =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform)).unwrap();
    assert_eq!(n_res.n_per_group, 84);
    oracles.assert_assertion("hotelling_exact_r_power_and_sample_size", "continuous_n_r03_a05_p80", n_res.continuous_n);

    // Independent cross-check against Fisher (1928) / Anderson Ch. 4 representation:
    // T = r * sqrt(n - 2) / sqrt(1 - r^2) | U ~ t_{n-2}(delta = rho / sqrt(1 - rho^2) * sqrt(U)), U ~ chi^2_{n-1}.
    let mixture_check = |n: f64, r: f64, alpha: f64, tail_mode: TailMode| -> f64 {
        let df_t = n - 2.0;
        let nu_u = n - 1.0;
        let f = r / (1.0 - r * r).sqrt();
        let lo = (nu_u - 10.0 * (2.0 * nu_u).sqrt()).max(1e-8);
        let hi = nu_u + 12.0 * (2.0 * nu_u).sqrt();
        let splits = [lo, (lo + nu_u) * 0.5, nu_u, (nu_u + hi) * 0.5, hi];
        let cond_pow = |u: f64| -> f64 {
            let delta = f * u.sqrt();
            let p_cond = match tail_mode {
                TailMode::TwoSided => {
                    let tc = student_t_two_sided_isf(alpha, df_t).unwrap();
                    nct_sf(tc, df_t, delta).unwrap() + nct_cdf(-tc, df_t, delta).unwrap()
                }
                TailMode::OneSided(OneSidedDirection::Greater) => {
                    let tc = student_t_isf(alpha, df_t).unwrap();
                    nct_sf(tc, df_t, delta).unwrap()
                }
                TailMode::OneSided(OneSidedDirection::Less) => {
                    let tc = student_t_isf(alpha, df_t).unwrap();
                    nct_cdf(-tc, df_t, delta).unwrap()
                }
            };
            p_cond * chi2_pdf(u, nu_u).unwrap()
        };
        splits.windows(2).map(|w| gauss_legendre_32(cond_pow, w[0], w[1])).sum()
    };

    for (n, r, alpha, tail) in [
        (12.0, 0.45, 0.05, TailMode::TwoSided),
        (25.0, -0.35, 0.05, TailMode::OneSided(OneSidedDirection::Less)),
        (60.0, 0.25, 0.01, TailMode::OneSided(OneSidedDirection::Greater)),
    ] {
        let mut req = PowerAnalysisRequest::correlation(r, alpha, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
        req.solve_target = PowerSolveTarget::Power;
        req.sample_size = Some(n);
        req.tail_mode = tail;
        let got = solve_power(&req).unwrap().achieved_power;
        let expected_mix = mixture_check(n, r, alpha, tail);
        assert_approx_eq(got, expected_mix, 1e-8, 1e-8, "Exact r matches chi2_{n-1} mixture of nct(n-2)");
    }

    // Null correlation r = 0 gives exact alpha across small and large n and all tail modes.
    for n in [2.5, 3.0, 10.0, 84.0] {
        for tail in [TailMode::TwoSided, TailMode::OneSided(OneSidedDirection::Greater), TailMode::OneSided(OneSidedDirection::Less)] {
            let mut req = PowerAnalysisRequest::correlation(0.0, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
            req.solve_target = PowerSolveTarget::Power;
            req.sample_size = Some(n);
            req.tail_mode = tail;
            assert_approx_eq(solve_power(&req).unwrap().achieved_power, 0.05, 1e-12, 1e-12, "Null exact r == alpha");
        }
    }

    // Extreme-n / extreme-r stability and DetectableEffect roundtrip under ExactTTransform.
    for (n, r) in [(2.25, 0.5), (3.0, 0.99), (10_000.0, 0.03), (100_000.0, 0.9)] {
        let mut req = PowerAnalysisRequest::correlation(r, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
        req.solve_target = PowerSolveTarget::Power;
        req.sample_size = Some(n);
        let p = solve_power(&req).unwrap().achieved_power;
        assert!(p.is_finite() && (0.0..=1.0).contains(&p) && p > 0.05, "invalid exact power {p} at n={n}, r={r}");
    }

    let mut eff_req = PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
    eff_req.solve_target = PowerSolveTarget::DetectableEffect;
    eff_req.sample_size = Some(84.0);
    let det = solve_power(&eff_req).unwrap();
    let mut check_pow =
        PowerAnalysisRequest::correlation(det.effect_size, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
    check_pow.solve_target = PowerSolveTarget::Power;
    check_pow.sample_size = Some(84.0);
    assert_approx_eq(solve_power(&check_pow).unwrap().achieved_power, 0.80, 1e-10, 1e-10, "ExactTTransform effect_size roundtrip");
}
#[test]
fn correlation_and_simple_linear_regression_n_convention_alignment() {
    // Cohen (1988, Ch. 9, Eq. 9.2.3, p. 414) and Chow, Shao & Wang (2008, §10.2):
    // Fixed-x slope t-test (CorrelationPowerMethod::ConditionalSlopeT) and SimpleLinearRegression
    // share df = n - 2 and lambda = n * f^2 where f^2 = r^2 / (1 - r^2) = R^2 / (1 - R^2).
    for (r, alpha, target_pow) in [(0.3_f64, 0.05, 0.80), ((0.15_f64 / 1.15_f64).sqrt(), 0.05, 0.80), (0.45, 0.01, 0.90)] {
        let r2 = r * r;
        let f2 = r2 / (1.0 - r2);

        let corr_n =
            solve_power(&PowerAnalysisRequest::correlation(r, alpha, target_pow).with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT))
                .unwrap();
        let mut reg_r2_req = PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression).with_effect(PowerEffectSpec::RSquared(r2));
        reg_r2_req.alpha = alpha;
        reg_r2_req.target_power = Some(target_pow);
        let reg_r2_n = solve_power(&reg_r2_req).unwrap();

        let mut reg_f2_req = PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression).with_effect(PowerEffectSpec::Standardized(f2));
        reg_f2_req.alpha = alpha;
        reg_f2_req.target_power = Some(target_pow);
        let reg_f2_n = solve_power(&reg_f2_req).unwrap();

        assert_eq!(corr_n.n_per_group, reg_r2_n.n_per_group);
        assert_eq!(corr_n.n_per_group, reg_f2_n.n_per_group);
        assert_approx_eq(
            corr_n.continuous_n,
            reg_r2_n.continuous_n,
            1e-11,
            1e-11,
            "Correlation ConditionalSlopeT vs Regression RSquared continuous_n",
        );
        assert_approx_eq(corr_n.continuous_n, reg_f2_n.continuous_n, 1e-11, 1e-11, "Correlation ConditionalSlopeT vs Regression f2 continuous_n");
        assert_approx_eq(corr_n.achieved_power, reg_r2_n.achieved_power, 1e-12, 1e-12, "Aligned achieved_power");
    }

    // Signed RegressionSlope alignment across TwoSided and OneSided(Less) with negative correlation.
    let r_neg = -0.35_f64;
    let beta1 = -0.7_f64;
    let sigma_x = 1.5_f64;
    let sigma_eps = (beta1.abs() * sigma_x) * (1.0 - r_neg * r_neg).sqrt() / r_neg.abs();
    for tail in [TailMode::TwoSided, TailMode::OneSided(OneSidedDirection::Less)] {
        let mut c_req = PowerAnalysisRequest::correlation(r_neg, 0.05, 0.80)
            .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(60.0);
        c_req.tail_mode = tail;
        let mut r_req = PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression)
            .with_effect(PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps })
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(60.0);
        r_req.tail_mode = tail;
        let c_ev = solve_power(&c_req).unwrap();
        let r_ev = solve_power(&r_req).unwrap();
        assert_approx_eq(c_ev.achieved_power, r_ev.achieved_power, 1e-12, 1e-12, "Signed slope vs negative correlation power alignment");
    }

    // Detectable effect roundtrip equivalence: r^2 == implied_r_squared == f^2 / (1 + f^2).
    let mut c_det = PowerAnalysisRequest::correlation(0.3, 0.05, 0.80)
        .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(55.0);
    c_det.alpha = 0.05;
    let mut r_det = PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression)
        .with_effect(PowerEffectSpec::Standardized(0.15))
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(55.0);
    r_det.alpha = 0.05;
    let c_eff = solve_power(&c_det).unwrap();
    let r_eff = solve_power(&r_det).unwrap();
    let f2_solved = r_eff.effect_size;
    assert_approx_eq(c_eff.effect_size.powi(2), f2_solved / (1.0 + f2_solved), 1e-10, 1e-10, "Detectable r^2 == f^2/(1+f^2)");

    // Exact bivariate-normal r (n=84 at rho=0.3) vs aligned fixed-x slope (n=82 at r=0.3, R^2=0.09).
    let exact_r_n =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform)).unwrap();
    let fixed_x_n =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)).unwrap();
    assert_eq!(exact_r_n.n_per_group, 84);
    assert_eq!(fixed_x_n.n_per_group, 82);
}
#[test]
fn pillar3_clustering_all_distances_linkages_cophenetic_silhouettes_and_sweep() {
    let rows = vec![vec![1.0, 1.0, 0.0], vec![1.1, 0.9, 0.0], vec![5.0, 5.1, 1.0], vec![5.2, 4.9, 1.1], vec![0.0, 0.0, 0.0], vec![2.0, 2.0, 2.0]];
    for dist in [ClusterDistance::Euclidean, ClusterDistance::Manhattan, ClusterDistance::Pearson, ClusterDistance::Cosine] {
        let dmat = pairwise_distance_matrix(&rows, dist).unwrap();
        assert_eq!(dmat.len(), rows.len());
        for (i, drow) in dmat.iter().enumerate() {
            assert_close(drow[i], 0.0, 1e-12, "diagonal distance zero");
            for (j, &val) in drow.iter().enumerate() {
                assert!(val.is_finite() && val >= 0.0);
                assert_close(val, dmat[j][i], 1e-12, "symmetric distance");
            }
        }
        assert_close(pairwise_distance_value(&rows[4], &rows[4], dist).unwrap(), 0.0, 1e-12, "zero self-distance");
        assert!(pairwise_distance_value(&rows[4], &rows[0], dist).unwrap().is_finite());

        for linkage in [
            ClusterLinkage::Ward,
            ClusterLinkage::Complete,
            ClusterLinkage::Single,
            ClusterLinkage::Upgma,
            ClusterLinkage::Wpgma,
            ClusterLinkage::Centroid,
            ClusterLinkage::Median,
        ] {
            let merges = hierarchical_clustering_with_metrics(&rows, dist, linkage).unwrap();
            assert_eq!(merges.len(), rows.len() - 1);
            let coph = cophenetic_distance_matrix(rows.len(), &merges).unwrap();
            let coph_r = cophenetic_correlation(&dmat, &coph).unwrap();
            assert!(coph_r.is_finite() && (-1.0..=1.0 + 1e-12).contains(&coph_r));
            let cut3 = cut_dendrogram(rows.len(), &merges, 3).unwrap();
            assert!(cut3.len() == rows.len() && cut3.iter().all(|&c| c < 3));
        }

        let km = kmeans_pp_with_distance(&rows, 3, dist, 42).unwrap();
        assert!(km.k == 3 && km.wcss.is_finite() && km.wcss >= 0.0 && km.mean_silhouette.is_finite());
    }

    let mv_sheet = mv_num_sheet(
        "mv-clust",
        &[("X1", &[1.0, 0.9, 0.1, 0.2, 0.1, 0.2]), ("X2", &[0.2, 0.1, 1.0, 0.9, 0.2, 0.1]), ("X3", &[0.1, 0.2, 0.2, 0.1, 1.0, 0.9])],
    );
    let cl_res = run_kind(
        &mv_sheet,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(3),
            distance: ClusterDistance::Cosine,
            linkage: ClusterLinkage::Upgma,
            k_sweep_max: Some(5),
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )
    .unwrap();
    assert!(scalar(&cl_res, "cophenetic_r") > 0.7);
    for (tab_id, expected_rows) in [
        ("kmeans-clusters", 3),
        ("kmeans-assignments", 6),
        ("kmeans-sweep-curve", 4),
        ("hierarchical-dendrogram", 5),
        ("hierarchical-cut-silhouettes", 4),
        ("clustering-distance-matrix", 6),
        ("cophenetic-distance-matrix", 6),
    ] {
        assert_eq!(tab_by_id(&cl_res, tab_id).rows.len(), expected_rows, "{tab_id}");
    }
    assert!(tab_by_id(&cl_res, "clustering-diagnostics").row_labels.iter().any(|l| l == "Cophenetic correlation (r)"));
}

#[test]
fn cb171_spearman_exact_permutation_small_n_and_perfect_order_oracles() {
    // Verified against R `stats::cor.test(..., method = "spearman", exact = TRUE)`.
    let p4 = spearman_correlation(&[1.0, 2.0, 3.0, 4.0], &[10.0, 20.0, 30.0, 40.0]).unwrap();
    assert_close(p4.r, 1.0, 1e-12, "n=4 rho");
    assert_close(p4.p_value, 2.0 / 24.0, 1e-12, "n=4 exact P = 1/12");

    let p5 = spearman_correlation(&[1.0, 2.0, 3.0, 4.0, 5.0], &[2.0, 3.5, 9.0, 20.0, 50.0]).unwrap();
    assert_close(p5.r, 1.0, 1e-12, "n=5 rho");
    assert_close(p5.p_value, 2.0 / 120.0, 1e-12, "n=5 exact P = 1/60");

    let p5_neg08 = spearman_correlation(&[1.0, 2.0, 3.0, 4.0, 5.0], &[4.0, 5.0, 2.0, 3.0, 1.0]).unwrap();
    assert_close(p5_neg08.r, -0.8, 1e-12, "n=5 rho=-0.8");
    assert_close(p5_neg08.p_value, 16.0 / 120.0, 1e-12, "n=5 rho=-0.8 exact P = 0.133333...");

    let p6 = spearman_correlation(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
    assert_close(p6.p_value, 2.0 / 720.0, 1e-12, "n=6 exact P");

    let x8: Vec<f64> = (1..=8).map(|v| v as f64).collect();
    let p8 = spearman_correlation(&x8, &x8).unwrap();
    assert_close(p8.p_value, 2.0 / 40320.0, 1e-12, "n=8 exact P");

    let x10: Vec<f64> = (1..=10).map(|v| v as f64).collect();
    let p10 = spearman_correlation(&x10, &x10).unwrap();
    assert_close(p10.p_value, 2.0 / 3_628_800.0, 1e-14, "n=10 exact |rho|=1 P");
}

#[test]
fn cb172_correlation_matrix_omits_diagonal_p_q_and_reports_pairwise_n_tab() {
    use curvebook_doc::CorrelationMethod;

    let sh = mv_opt_sheet(
        "cb172",
        &[
            ("A", &[Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(6.0)]),
            ("B", &[Some(2.0), Some(4.0), Some(5.0), Some(8.0), Some(9.0), Some(11.0)]),
            ("C", &[Some(3.0), None, Some(1.0), Some(4.0), None, Some(2.0)]),
        ],
    );
    for method in [CorrelationMethod::Pearson, CorrelationMethod::Spearman, CorrelationMethod::KendallTauB] {
        let res =
            run_kind(&sh, AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(method) })).unwrap();
        let tab_p = tab_by_id(&res, "corr-matrix-p");
        let tab_q = tab_by_id(&res, "corr-matrix-fdr");
        let tab_n = tab_by_id(&res, "corr-matrix-n");
        for i in 0..3 {
            assert_eq!(tab_p.rows[i][i], ResultCell::Empty, "{method:?} diag P[{i},{i}] must be empty");
            assert_eq!(tab_q.rows[i][i], ResultCell::Empty, "{method:?} diag q[{i},{i}] must be empty");
        }
        assert_eq!(tab_n.rows[0][0], ResultCell::Integer(6));
        assert_eq!(tab_n.rows[0][1], ResultCell::Integer(6));
        assert_eq!(tab_n.rows[0][2], ResultCell::Integer(4));
        assert_eq!(tab_n.rows[2][0], ResultCell::Integer(4));
        assert_eq!(tab_n.rows[1][2], ResultCell::Integer(4));
        assert_eq!(tab_n.rows[2][2], ResultCell::Integer(4));
    }
}

#[test]
fn cb173_kendall_knight_matches_bruteforce_with_ties_scales_and_cancels() {
    use curvebook_doc::{AnalysisSpec, CorrelationMethod};
    use curvebook_stats::{CancellableStatsError, run_analysis_cancellable};
    use std::sync::atomic::AtomicBool;

    // Brute-force oracle across varied tie topologies (including -0.0 vs +0.0 and overlapping x/y ties).
    let fixtures: &[(&[f64], &[f64])] = &[
        (&[-0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 3.0, 3.0], &[5.0, 5.0, 5.0, 2.0, 8.0, 5.0, 1.0, 5.0]),
        (&[1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 5.0], &[9.0, 3.0, 9.0, 3.0, 5.0, 5.0, 1.0, 7.0, 2.0]),
        (&[4.0, 1.0, 2.0, 2.0, 3.0, 5.0, 5.0, 1.0], &[1.0, 4.0, 4.0, 2.0, 3.0, 1.0, 2.0, 4.0]),
    ];
    for &(xs, ys) in fixtures {
        let got = kendall_tau_b(xs, ys).unwrap();
        let mut c = 0.0_f64;
        let mut d = 0.0_f64;
        let mut tx = 0.0_f64;
        let mut ty = 0.0_f64;
        for i in 0..xs.len() {
            for j in (i + 1)..xs.len() {
                if xs[i] == xs[j] && ys[i] == ys[j] {
                    tx += 1.0;
                    ty += 1.0;
                } else if xs[i] == xs[j] {
                    tx += 1.0;
                } else if ys[i] == ys[j] {
                    ty += 1.0;
                } else if (xs[i] > xs[j]) == (ys[i] > ys[j]) {
                    c += 1.0;
                } else {
                    d += 1.0;
                }
            }
        }
        let n0 = 0.5 * (xs.len() as f64) * ((xs.len() - 1) as f64);
        let want_tau = (c - d) / ((n0 - tx) * (n0 - ty)).sqrt();
        assert_close(got.r, want_tau, 1e-14, "Knight O(n log n) matches brute force tau_b");
    }

    // Large scale check: 100,000 points finishes quickly in O(n log n).
    let n_big = 100_000_usize;
    let mut rng = DeterministicRng::from_seed(0xC8173_u64);
    let mut big_x = Vec::with_capacity(n_big);
    let mut big_y = Vec::with_capacity(n_big);
    for i in 0..n_big {
        big_x.push((i % 97) as f64 + rng.next_f64());
        big_y.push(((i * 7) % 89) as f64 + rng.next_f64());
    }
    let big_res = kendall_tau_b(&big_x, &big_y).unwrap();
    assert!(big_res.r.is_finite() && big_res.p_value.is_finite());

    // Cooperative cancellation stops correlation matrix promptly.
    let sh = mv_num_sheet("cb173-cancel", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[2.0, 1.0, 4.0, 3.0]), ("C", &[4.0, 3.0, 2.0, 1.0])]);
    let spec = AnalysisSpec::new(
        "cb173-cancel-an",
        sh.id.clone(),
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::KendallTauB) }),
    )
    .unwrap();
    let cancel = AtomicBool::new(true);
    assert!(matches!(run_analysis_cancellable(&sh, &spec, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
}

#[test]
fn spearman_asymmetric_ties_roc_zero_se_and_clustering_scale_invariance() {
    use curvebook_doc::{ClusterDistance, ClusterLinkage, RocCiMethod};
    use curvebook_stats::multivariate::{hierarchical_clustering_with_metrics, pairwise_distance_matrix, spearman_correlation};
    use curvebook_stats::roc::{compare_roc_unpaired, roc_curve_analysis};

    // CB-713: n=10 asymmetric ties with rho=-1.0 has exact two-sided p = 1/45 and sign invariance.
    let x = [0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let y = [1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let sp_neg = spearman_correlation(&x, &y).expect("spearman neg");
    let sp_pos = spearman_correlation(&x, &x).expect("spearman pos");
    assert!((sp_neg.p_value - 1.0 / 45.0).abs() < 1e-12, "p_neg={}", sp_neg.p_value);
    assert!((sp_neg.p_value - sp_pos.p_value).abs() < 1e-12, "sign invariance broken: {} vs {}", sp_neg.p_value, sp_pos.p_value);

    // CB-714: Zero-SE ROC comparison with non-zero auc_diff returns z = +inf, p = 0.0.
    let r1 = roc_curve_analysis(&[0.0, 0.1, 0.2], &[0.8, 0.9, 1.0], RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).expect("roc1");
    let r2 = roc_curve_analysis(&[0.8, 0.9, 1.0], &[0.0, 0.1, 0.2], RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).expect("roc2");
    let cmp = compare_roc_unpaired(&r1, &r2);
    assert!(cmp.auc_diff > 0.5 && cmp.z_statistic.is_infinite() && cmp.z_statistic > 0.0 && cmp.p_value == 0.0);

    // CB-818: Cosine and Pearson clustering distances are scale-invariant at 1e-8 and 1e100.
    for scale in [1e-8_f64, 1e100_f64] {
        let rows = vec![vec![scale, 0.0], vec![2.0 * scale, 0.0], vec![-scale, 0.0]];
        let d_cos = pairwise_distance_matrix(&rows, ClusterDistance::Cosine).expect("cosine");
        assert!(d_cos[0][1].abs() < 1e-12, "scale={scale} parallel cosine={}", d_cos[0][1]);
        assert!((d_cos[0][2] - 2.0).abs() < 1e-12, "scale={scale} antipodal cosine={}", d_cos[0][2]);
        let rows_p = vec![vec![1.0 * scale, 2.0 * scale, 3.0 * scale], vec![2.0 * scale, 4.0 * scale, 6.0 * scale]];
        let d_pear = pairwise_distance_matrix(&rows_p, ClusterDistance::Pearson).expect("pearson");
        assert!(d_pear[0][1].abs() < 1e-12, "scale={scale} pearson={}", d_pear[0][1]);
    }

    // CB-799: Lance-Williams Ward/Centroid at 1e160 must not overflow to NaN -> 0.0.
    let big_rows = vec![vec![0.0, 0.0], vec![1e160, 0.0], vec![0.0, 2e160], vec![3e160, 4e160]];
    let merges = hierarchical_clustering_with_metrics(&big_rows, ClusterDistance::Euclidean, ClusterLinkage::Ward).expect("ward 1e160");
    assert!(merges.iter().all(|m| m.distance.is_finite() && m.distance > 1e159), "merges={merges:?}");
}

#[test]
fn cancellation_for_clustering_mice_pca_and_fisher_rxc() {
    use curvebook_stats::CancellableStatsError;
    use curvebook_stats::categorical::fisher_exact_rxc_cancellable;
    use curvebook_stats::multivariate::{MultipleImputationConfig, mice_predictive_mean_matching_cancellable, pca_analysis_cancellable};
    use std::sync::atomic::AtomicBool;

    let cancel = AtomicBool::new(true);
    let counts = vec![vec![5_u64, 3, 2], vec![2, 6, 4], vec![1, 2, 7]];
    assert!(matches!(fisher_exact_rxc_cancellable(&counts, Some(&cancel)), Err(CancellableStatsError::Cancelled)));

    let mat = DenseMatrix::from_row_major(5, 2, vec![1.0, 2.0, 2.0, 3.0, 3.0, 5.0, 4.0, 6.0, 5.0, 9.0]).unwrap();
    let labels = vec!["X1".to_owned(), "X2".to_owned()];
    assert!(matches!(pca_analysis_cancellable(&mat, &labels, true, Some(7), Some(&cancel)), Err(CancellableStatsError::Cancelled)));

    let cols = vec![vec![Some(1.0), Some(2.0), None, Some(4.0)], vec![Some(2.0), None, Some(6.0), Some(8.0)]];
    let cfg = MultipleImputationConfig {
        imputations_m: 3,
        max_iters: 2,
        seed: 7,
        response_col: None,
        predictor_cols: Vec::new(),
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    assert!(matches!(mice_predictive_mean_matching_cancellable(&labels, &cols, &cfg, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
}

#[test]
fn multiple_imputation_marks_aliased_regression_predictors() {
    let x1 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let y_a = [3.0, 5.0, 7.0, 9.0, 11.0, 13.0];
    let y_mi: Vec<Option<f64>> = y_a.iter().enumerate().map(|(i, &v)| if i == 3 { None } else { Some(v) }).collect();
    let x_mi: Vec<Option<f64>> = x1.iter().copied().map(Some).collect();
    let r_mi = run_kind(
        &mv_opt_sheet("mial", &[("Y", &y_mi), ("X1", &x_mi), ("X2", &x_mi)]),
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 3,
            max_iters: 5,
            seed: 19,
            response_column: Some(0),
            predictor_columns: vec![1, 2],
        }),
    )
    .unwrap();
    assert!(tab_by_id(&r_mi, "mi-pooled-regression").rows.iter().any(|r| matches!(&r[0], ResultCell::Text(s) if s == "Aliased")));
}
