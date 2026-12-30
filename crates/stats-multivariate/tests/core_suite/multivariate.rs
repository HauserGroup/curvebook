//! Correlation (Kendall, Spearman, Pearson), PCA (Horn PA, scaling), hierarchical/K-means
//! clustering, and multiple imputation (Rubin pooling) tests and `D1` R oracles.

use crate::common::{assert_close, cell_p, mv_num_sheet, mv_opt_sheet, presum_col_sheet, run_kind, run_kind_cancellable, scalar, tab_by_id};
use curvebook_doc::{
    AnalysisKind, Cell, ClusterDistance, ClusterLinkage, CorrelationMethod, DataSheet, MultivariateSpec, ResultCell, SubcolumnMode, TableArchetype,
    XColumnMode, XyTable,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::student_t_two_sided_isf;
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::SummaryMoments;
use curvebook_stats_multivariate::multivariate::{
    LinkageMethod, MAX_CLUSTERING_N, MultipleImputationConfig, cophenetic_correlation, cophenetic_distance_matrix, correlation_matrix,
    cut_dendrogram, hierarchical_clustering, hierarchical_clustering_with_metrics, kendall_tau_b, kmeans_pp, kmeans_pp_with_distance,
    mice_predictive_mean_matching, pairwise_distance_matrix, pairwise_distance_value, pca_analysis, pearson_correlation, rubin_pool_estimates,
    spearman_correlation,
};
use curvebook_stats_multivariate::{CancellableStatsError, StatsError};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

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
        assert_eq!(coph.len(), 4);
        for (i, row) in coph.iter().enumerate() {
            assert_eq!(row.len(), 4);
            for &d in &row[(i + 1)..4] {
                assert_close(d, side, 1e-12, id);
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
    let cancel = AtomicBool::new(true);
    assert!(matches!(
        run_kind_cancellable(
            &sh,
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::KendallTauB) }),
            Some(&cancel),
        ),
        Err(CancellableStatsError::Cancelled)
    ));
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

#[test]
fn oracle_multivariate_correlations_pca_and_clustering() {
    let oracles = CaseFile::from_json_str(
        "reference_categorical_survival_glm.json",
        include_str!("../../../stats/tests/oracles/reference_categorical_survival_glm.json"),
    )
    .expect("valid reference_categorical_survival_glm.json");
    let v1 = [2.5, 0.5, 2.2, 1.9, 3.1, 2.3, 2.0, 1.0, 1.5, 1.1];
    let v2 = [2.4, 0.7, 2.9, 2.2, 3.0, 2.7, 1.6, 1.1, 1.6, 0.9];
    let v3 = [1.1, 0.2, 1.5, 1.0, 1.8, 1.3, 0.9, 0.5, 0.8, 0.4];

    let cp = pearson_correlation(&v1, &v2, ConfidenceLevel::DEFAULT_95).unwrap();
    let pci = cp.ci.unwrap();
    let cs = spearman_correlation(&v1, &v2).unwrap();
    let ck = kendall_tau_b(&v1, &v2).unwrap();

    let o1: Vec<Option<f64>> = v1.iter().copied().map(Some).collect();
    let o2: Vec<Option<f64>> = v2.iter().copied().map(Some).collect();
    let o3: Vec<Option<f64>> = v3.iter().copied().map(Some).collect();
    let cmat = correlation_matrix(&[("V1", &o1), ("V2", &o2), ("V3", &o3)], false).unwrap();
    assert_approx_eq(cmat.r_matrix[0][1], cp.r, 1e-12, 0.0, "cmat[0][1]");
    assert!(cmat.fdr_q_matrix[0][1] < 0.001);

    let pca_flat: Vec<f64> = (0..10).flat_map(|i| [v1[i], v2[i], v3[i]]).collect();
    let pca_mat = DenseMatrix::from_row_major(10, 3, pca_flat).unwrap();
    let labels = vec![String::from("v1"), String::from("v2"), String::from("v3")];

    let pca_cov = pca_analysis(&pca_mat, &labels, false, None).unwrap();
    let pca_cor = pca_analysis(&pca_mat, &labels, true, Some(42)).unwrap();
    assert_approx_eq(pca_cor.eigenvalues.iter().sum(), 3.0, 1e-11, 0.0, "PCA trace == p");
    assert_eq!(pca_cor.kaiser_components, 1);
    assert_eq!(pca_cor.parallel_analysis_components, Some(1));

    let pts = vec![vec![0.0, 0.0], vec![0.0, 1.0], vec![3.0, 0.0], vec![5.0, 4.0], vec![5.0, 5.0]];
    let hc_s: Vec<f64> = hierarchical_clustering(&pts, LinkageMethod::Single).unwrap().iter().map(|m| m.distance).collect();
    let hc_c: Vec<f64> = hierarchical_clustering(&pts, LinkageMethod::Complete).unwrap().iter().map(|m| m.distance).collect();
    let hc_a: Vec<f64> = hierarchical_clustering(&pts, LinkageMethod::Average).unwrap().iter().map(|m| m.distance).collect();
    let hc_w: Vec<f64> = hierarchical_clustering(&pts, LinkageMethod::WardD2).unwrap().iter().map(|m| m.distance).collect();

    oracles.assert_case(
        "multivariate_correlations_pca_clustering",
        &[
            ("pearson_r", cp.r.into()),
            ("pearson_t", cp.statistic.into()),
            ("pearson_p", cp.p_value.into()),
            ("pearson_ci_lo", pci.0.into()),
            ("pearson_ci_hi", pci.1.into()),
            ("spearman_r", cs.r.into()),
            ("spearman_p", cs.p_value.into()),
            ("kendall_r", ck.r.into()),
            ("kendall_p", ck.p_value.into()),
            ("pca_cov_eig", pca_cov.eigenvalues.clone().into()),
            ("pca_cov_load", vec![pca_cov.loadings[0][0].abs(), pca_cov.loadings[1][0].abs(), pca_cov.loadings[2][0].abs()].into()),
            ("pca_cor_eig", pca_cor.eigenvalues.clone().into()),
            ("hc_single", hc_s.into()),
            ("hc_complete", hc_c.into()),
            ("hc_average", hc_a.into()),
            ("hc_ward", hc_w.into()),
        ],
    );

    // Well-separated k-means++
    let km_pts = vec![
        vec![0.0, 0.0],
        vec![0.2, -0.1],
        vec![-0.2, 0.1],
        vec![10.0, 0.0],
        vec![10.1, 0.2],
        vec![9.9, -0.2],
        vec![0.0, 10.0],
        vec![0.1, 10.2],
        vec![-0.1, 9.8],
    ];
    let km = kmeans_pp(&km_pts, 3, 7).unwrap();
    assert!(km.mean_silhouette > 0.9);
}

#[test]
fn covariance_pca_extreme_scales_pcr_aliased_pcs_generated_seq_and_mixed_spearman_note() {
    use curvebook_doc::{
        AnalysisKind, Cell, CorrelationMethod, DataSheet, MultivariateSpec, PcaRetentionRule, ResultCell, SequenceProgression, SheetId,
        SubcolumnMode, TableArchetype, XColumnMode, XyTable,
    };
    use curvebook_math::DenseMatrix;

    // 1. Covariance PCA (standardize = false) at 1e-160 and 1e160 succeeds and preserves proportions/Kaiser/loadings.
    let v1 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let v2 = [2.1, 3.9, 6.2, 7.8, 10.1, 12.2, 13.9, 16.0];
    let v3 = [5.0, 1.0, 4.0, 2.0, 6.0, 3.0, 7.0, 4.0];
    let labels = vec![String::from("V1"), String::from("V2"), String::from("V3")];
    let flat_unit: Vec<f64> = (0..8).flat_map(|i| [v1[i], v2[i], v3[i]]).collect();
    let mat_unit = DenseMatrix::from_row_major(8, 3, flat_unit.clone()).unwrap();
    let base_cov = pca_analysis(&mat_unit, &labels, false, None).unwrap();
    for scale in [1e-160_f64, 1e160_f64] {
        let flat_s: Vec<f64> = flat_unit.iter().map(|&v| v * scale).collect();
        let mat_s = DenseMatrix::from_row_major(8, 3, flat_s).unwrap();
        let pca_s = pca_analysis(&mat_s, &labels, false, None).unwrap();
        assert_eq!(pca_s.kaiser_components, base_cov.kaiser_components, "scale={scale:e} kaiser");
        for i in 0..3 {
            assert_approx_eq(pca_s.variance_proportion[i], base_cov.variance_proportion[i], 1e-12, 1e-12, "variance_proportion");
            assert_approx_eq(pca_s.cumulative_proportion[i], base_cov.cumulative_proportion[i], 1e-12, 1e-12, "cumulative_proportion");
            for j in 0..3 {
                assert_approx_eq(pca_s.loadings[i][j].abs(), base_cov.loadings[i][j].abs(), 1e-12, 1e-12, "loadings");
            }
        }
    }

    // 2. PCR with collinear predictors and SelectAll does not poison pcr-predictors with NaN.
    let y_pcr = [3.0, 5.2, 7.1, 8.9, 11.2, 13.0, 15.1, 16.8];
    let x1_pcr = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let x2_pcr: Vec<f64> = x1_pcr.iter().map(|&v| 2.0 * v).collect(); // exact collinear duplicate -> zero-variance PC2
    let pcr_sheet = mv_num_sheet("pcr-collinear", &[("Y", &y_pcr), ("X1", &x1_pcr), ("X2", &x2_pcr)]);
    let pcr_res = run_kind(
        &pcr_sheet,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            retention_rule: PcaRetentionRule::SelectAll,
            parallel_analysis_seed: None,
            pcr_outcome_column: Some(0),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    let pred_tab = tab_by_id(&pcr_res, "pcr-predictors");
    for (lbl, row) in pred_tab.row_labels.iter().zip(&pred_tab.rows) {
        assert!(matches!(row[0], ResultCell::Number { value, .. } if value.is_finite()), "pcr-predictors {lbl} estimate poisoned: {:?}", row[0]);
        assert!(matches!(row[1], ResultCell::Number { value, .. } if value.is_finite()), "pcr-predictors {lbl} SE non-finite: {:?}", row[1]);
    }

    // 3. GeneratedSequence XY table with stale text in x_cells and missing Y reports accurate accounting.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 6).unwrap();
    xy.x_mode = XColumnMode::GeneratedSequence { start: 1.0, step: 1.0, progression: SequenceProgression::Arithmetic };
    for r in 0..6 {
        xy.x_cells[r][0] = Cell::text("stale_text");
        xy.data_sets[0].cells[r][0] = if r == 5 { Cell::empty() } else { Cell::number((r + 1) as f64) };
        xy.data_sets[1].cells[r][0] = if r == 5 { Cell::empty() } else { Cell::number(((r + 1) * 2) as f64 + (r % 2) as f64) };
    }
    let xy_ds = DataSheet::new(SheetId::new("xy-gen-pca"), "GenSeq PCA", TableArchetype::Xy(xy)).unwrap();
    let pca_gen = run_kind(
        &xy_ds,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            retention_rule: PcaRetentionRule::SelectAll,
            parallel_analysis_seed: None,
            pcr_outcome_column: None,
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    let acc = pca_gen.observation_accounting.as_ref().expect("accounting");
    assert_eq!(acc.ignored_non_numeric_cells, 0, "stale text in GeneratedSequence x_cells must not count as ignored non-numeric");
    assert_eq!(acc.omitted_missing, 1, "missing Y row with GeneratedSequence X must count as omitted_missing");

    // 4. CB-1355: Mixed exact (n = 4) and asymptotic (n = 15) Spearman matrix does not count asymptotic pair as exact.
    let x1: Vec<f64> = (1..=15).map(|i| i as f64).collect();
    let x2: Vec<f64> = (1..=15).map(|i| (i * 2) as f64).collect();
    let x3 = [4.0, 3.0, 2.0, 1.0];
    let mixed = super::common::col_sheet_hint(
        "sp-mixed-cb1355",
        curvebook_doc::ColumnDesignHint::UnpairedReplicates,
        &[("X1", x1.as_slice()), ("X2", x2.as_slice()), ("X3", &x3)],
    );
    let res_mixed = run_kind(
        &mixed,
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: true, method: Some(CorrelationMethod::Spearman) }),
    )
    .unwrap();
    let p_notes = tab_by_id(&res_mixed, "corr-matrix-p").footnotes.join(" ");
    assert!(
        p_notes.contains("2 of 2 exact test(s) (out of 3 pairwise test(s); exact for n <= 9)"),
        "expected honest exact-vs-total count, got: {p_notes}"
    );
    assert!(!p_notes.contains("2 of 3 exact test(s)"), "must not count asymptotic pair as exact: {p_notes}");
}

#[test]
fn pca_extra_matrices_rejects_empty_and_horn_parallel_analysis_handles_tall_wide_and_extreme_scales() {
    use curvebook_stats_multivariate::multivariate::{PcaResult, compute_pca_extra_matrices};

    // 1. 0 x 0 matrix must return EmptyInput without (n - 1) underflow panic.
    let empty_mat = DenseMatrix::zeros(0, 0).unwrap();
    let empty_pca = PcaResult {
        n: 0,
        p: 0,
        standardized: true,
        variable_labels: Vec::new(),
        eigenvalues: Vec::new(),
        variance_proportion: Vec::new(),
        cumulative_proportion: Vec::new(),
        kaiser_components: 0,
        parallel_analysis_thresholds: None,
        parallel_analysis_components: None,
        loadings: Vec::new(),
        scores: Vec::new(),
        variable_contributions_pct: Vec::new(),
    };
    assert!(matches!(compute_pca_extra_matrices(&empty_mat, &empty_pca), Err(StatsError::EmptyInput)));

    // 2. Horn parallel analysis produces finite positive thresholds for both n > p (tall)
    //    and p > n (wide), standardized and unstandardized, and scales covariantly with data units.
    let tall_vals = vec![1.0, 2.0, 0.5, 2.1, 3.8, 1.1, 3.0, 6.2, 1.4, 4.2, 8.1, 2.1, 5.1, 9.9, 2.5, 6.0, 12.1, 3.2, 7.2, 14.0, 3.5, 8.0, 16.2, 4.1];
    let tall = DenseMatrix::from_row_major(8, 3, tall_vals.clone()).unwrap();
    let tall_labels = vec![String::from("A"), String::from("B"), String::from("C")];
    let pa_std = pca_analysis(&tall, &tall_labels, true, Some(42)).unwrap();
    let th_std = pa_std.parallel_analysis_thresholds.as_ref().expect("tall standardized PA thresholds");
    assert_eq!(th_std.len(), 3);
    assert!(th_std.iter().all(|v| v.is_finite() && *v > 0.0));
    assert!(th_std[0] >= th_std[1] && th_std[1] >= th_std[2]);

    let pa_cov = pca_analysis(&tall, &tall_labels, false, Some(42)).unwrap();
    let th_cov = pa_cov.parallel_analysis_thresholds.as_ref().expect("tall unstandardized PA thresholds");
    let tall_scaled = DenseMatrix::from_row_major(8, 3, tall_vals.iter().map(|&v| v * 1e-10).collect()).unwrap();
    let pa_cov_sc = pca_analysis(&tall_scaled, &tall_labels, false, Some(42)).unwrap();
    let th_cov_sc = pa_cov_sc.parallel_analysis_thresholds.as_ref().expect("scaled PA thresholds");
    for (base_t, sc_t) in th_cov.iter().zip(th_cov_sc.iter()) {
        assert_approx_eq(*sc_t * 1e20, *base_t, 1e-8, 1e-8, "unstandardized PA threshold scale covariance");
    }

    // Wide matrix (n = 4, p = 6) exercises M M^T Gram path.
    let wide_vals: Vec<f64> = (0..24).map(|i| ((i * 7 + 3) % 13) as f64 + 0.1 * (i as f64)).collect();
    let wide = DenseMatrix::from_row_major(4, 6, wide_vals).unwrap();
    let wide_labels: Vec<String> = (1..=6).map(|i| format!("V{i}")).collect();
    let pa_wide = pca_analysis(&wide, &wide_labels, true, Some(99)).unwrap();
    let th_wide = pa_wide.parallel_analysis_thresholds.as_ref().expect("wide PA thresholds");
    assert_eq!(th_wide.len(), 4);
    assert!(th_wide.iter().all(|v| v.is_finite() && *v >= 0.0));
}

#[test]
fn cb1878_kmeans_assignments_records_exact_1based_source_rows_when_incomplete_rows_dropped() {
    use curvebook_doc::{MultipleVariablesTable, ResultCell, VariableRole};

    let mut mv = MultipleVariablesTable::new(2, 6).unwrap();
    mv.variables[0].title = String::from("X");
    mv.variables[0].role = VariableRole::Continuous;
    mv.variables[1].title = String::from("Y");
    mv.variables[1].role = VariableRole::Continuous;
    // Duplicate row titles (`ctrl`, `ctrl`, `ctrl`) with missing value in row index 1 (row 2).
    mv.row_titles = vec!["ctrl".into(), "ctrl".into(), "ctrl".into(), "trt".into(), "trt".into(), "trt".into()];
    let x_vals = [Some(1.0), None, Some(1.2), Some(10.0), Some(10.4), Some(10.8)];
    let y_vals = [Some(2.0), Some(2.1), Some(2.2), Some(20.0), Some(20.3), Some(20.6)];
    for r in 0..6 {
        mv.variables[0].cells[r] = x_vals[r].map_or_else(Cell::empty, Cell::number);
        mv.variables[1].cells[r] = y_vals[r].map_or_else(Cell::empty, Cell::number);
    }
    let ds = DataSheet::new("mv-cb1878", "MV Cluster Source Rows", TableArchetype::MultipleVariables(mv)).unwrap();
    let res = run_kind(
        &ds,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Ward,
            k_means_k: Some(2),
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )
    .unwrap();
    let tab = tab_by_id(&res, "kmeans-assignments");
    assert_eq!(tab.column_headers.get(2).map(String::as_str), Some("Source row"));
    assert_eq!(tab.rows.len(), 5);
    let src_rows: Vec<i64> = tab
        .rows
        .iter()
        .map(|row| match row.get(2) {
            Some(ResultCell::Integer(n)) => *n,
            other => panic!("expected integer Source row cell, got {other:?}"),
        })
        .collect();
    // Row 2 (0-based index 1) was omitted; remaining rows retain exact 1-based positions 1, 3, 4, 5, 6.
    assert_eq!(src_rows, vec![1, 3, 4, 5, 6]);
    assert_eq!(tab.row_labels, vec!["ctrl", "ctrl", "trt", "trt", "trt"]);
}

#[test]
fn cb1930_manova_rejects_constant_response_despite_floating_point_mean_rounding() {
    use curvebook_stats_multivariate::manova::one_way_manova;

    // Groups of 3, 3, and 20 with a constant second response (0.7, 0.1, 0.3, 0.5, 37.2):
    // rounding error in Neumaier mean differences must never fabricate a non-singular E matrix.
    let mut labels = Vec::with_capacity(26);
    labels.extend(std::iter::repeat_n(String::from("A"), 3));
    labels.extend(std::iter::repeat_n(String::from("B"), 3));
    labels.extend(std::iter::repeat_n(String::from("C"), 20));
    let y1: Vec<f64> = (0..26).map(|i| 10.0 + ((i * 7 + 3) % 11) as f64 * 0.4).collect();
    let names = vec![String::from("Y1"), String::from("ConstY2")];

    for &c in &[0.7_f64, 0.1, 0.3, 0.5, 37.2, 1e8, 1e-12] {
        let obs: Vec<Vec<f64>> = y1.iter().map(|&v| vec![v, c]).collect();
        let err = one_way_manova(&labels, &obs, &names, None).expect_err(&format!("constant {c} must fail"));
        assert!(matches!(err, StatsError::ZeroVariance { .. }), "constant {c}: expected ZeroVariance, got {err:?}");
    }

    // Piecewise-constant per group (0.1 / 0.2 / 0.3) also has mathematically zero error SSCP E[1][1].
    let obs_piecewise: Vec<Vec<f64>> = labels
        .iter()
        .zip(&y1)
        .map(|(g, &v)| {
            let c = match g.as_str() {
                "A" => 0.1,
                "B" => 0.2,
                _ => 0.3,
            };
            vec![v, c]
        })
        .collect();
    let err_pw = one_way_manova(&labels, &obs_piecewise, &names, None).expect_err("piecewise constant within groups must fail");
    assert!(matches!(err_pw, StatsError::ZeroVariance { .. }), "piecewise constant: expected ZeroVariance, got {err_pw:?}");

    // Legitimate high-offset response (1e8 + real within-group spread) must still succeed.
    let obs_shifted: Vec<Vec<f64>> = y1.iter().enumerate().map(|(i, &v)| vec![v, 1e8 + ((i * 5 + 1) % 7) as f64]).collect();
    let ok = one_way_manova(&labels, &obs_shifted, &names, None).expect("shifted non-constant response should succeed");
    assert!(ok.pillai.p_value.is_finite());
}

#[test]
fn correlation_ulp_constant_all_excluded_and_pca_pcr_extreme_scales() {
    use curvebook_doc::{CorrelationMethod, MultivariateSpec, PcaRetentionRule, ResultCell};
    use curvebook_stats_multivariate::multivariate::{
        correlation_matrix_with_method, kendall_tau_b, pca_analysis, pearson_correlation, spearman_correlation,
    };

    // 1. 1-ULP rounding jitter ([0.3; 5] ++ [0.1+0.2; 5]) must be treated as constant across Pearson, Spearman, and Kendall.
    let ulp: Vec<f64> = [0.3_f64; 5].into_iter().chain([0.1_f64 + 0.2_f64; 5]).collect();
    let ramp: Vec<f64> = (1..=10).map(|i| i as f64).collect();
    assert!(matches!(pearson_correlation(&ulp, &ramp, ConfidenceLevel::DEFAULT_95), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(spearman_correlation(&ulp, &ramp), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(kendall_tau_b(&ulp, &ramp), Err(StatsError::ZeroVariance { .. })));
    let ulp_opt: Vec<Option<f64>> = ulp.iter().copied().map(Some).collect();
    let ramp_opt: Vec<Option<f64>> = ramp.iter().copied().map(Some).collect();
    for method in [CorrelationMethod::Pearson, CorrelationMethod::Spearman, CorrelationMethod::KendallTauB] {
        let cm = correlation_matrix_with_method(&[("U", ulp_opt.as_slice()), ("R", ramp_opt.as_slice())], method).unwrap();
        assert!(cm.r_matrix[0][1].is_nan(), "{method:?} off-diagonal r must be NaN on 1-ULP constant column");
        assert!(cm.p_matrix[0][1].is_nan(), "{method:?} off-diagonal p must be NaN on 1-ULP constant column");
    }

    // 2. All-missing / all-excluded correlation matrix fails cleanly with InsufficientSampleSize.
    let empty_col: Vec<Option<f64>> = vec![None; 5];
    assert!(matches!(
        correlation_matrix_with_method(&[("A", empty_col.as_slice()), ("B", empty_col.as_slice())], CorrelationMethod::Pearson),
        Err(StatsError::InsufficientSampleSize { required: 3, actual: 0, .. })
    ));

    // 3. 1-ULP constant PCR outcome must fail cleanly with ZeroVariance rather than emitting false significance or zero-width CIs.
    let x1 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let x2 = [2.0, 1.5, 3.2, 2.8, 5.1, 4.9, 7.3, 6.7, 9.2, 8.8];
    let mv_pcr = mv_num_sheet("pcr-ulp-y", &[("X1", &x1), ("X2", &x2), ("Y", &ulp)]);
    let err_pcr = run_kind(
        &mv_pcr,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: None,
            pcr_outcome_column: Some(2),
            retention_rule: PcaRetentionRule::default(),
            emit_extra_matrices: false,
        }),
    )
    .expect_err("1-ULP constant PCR outcome must fail cleanly with ZeroVariance");
    assert!(matches!(err_pcr, StatsError::ZeroVariance { .. }), "expected ZeroVariance for 1-ULP PCR outcome, got {err_pcr:?}");

    // 4. Extreme-scale unstandardized PCA (1e160 & 1e-160) & sub-1e-30 standardized PCA preserve structure without silent Empty drops.
    let v1_b = [1.0, 1.2, 0.9, 1.1, 10.0, 10.3, 9.8, 10.1];
    let v2_b = [2.0, 2.3, 1.8, 2.1, 20.1, 19.7, 20.4, 19.9];
    let var_lbls = vec![String::from("V1"), String::from("V2")];
    let flat_base: Vec<f64> = v1_b.iter().zip(&v2_b).flat_map(|(&a, &b)| [a, b]).collect();
    let mat_base = DenseMatrix::from_row_major(8, 2, flat_base.clone()).unwrap();
    let pca_base = pca_analysis(&mat_base, &var_lbls, false, Some(42)).unwrap();
    let mat_tiny = DenseMatrix::from_row_major(8, 2, flat_base.iter().map(|&v| v * 1e-160).collect()).unwrap();
    let pca_tiny = pca_analysis(&mat_tiny, &var_lbls, false, Some(42)).unwrap();
    assert_approx_eq(pca_tiny.variance_proportion[0], pca_base.variance_proportion[0], 1e-10, 1e-10, "1e-160 PCA variance proportion");
    let mat_sub30 = DenseMatrix::from_row_major(8, 2, flat_base.iter().map(|&v| v * 1e-40).collect()).unwrap();
    let pca_sub30 = pca_analysis(&mat_sub30, &var_lbls, true, Some(42)).unwrap();
    assert_approx_eq(
        pca_sub30.eigenvalues[0],
        pca_analysis(&mat_base, &var_lbls, true, Some(42)).unwrap().eigenvalues[0],
        1e-10,
        1e-10,
        "1e-40 std PCA",
    );

    let v1_hi: Vec<f64> = v1_b.iter().map(|&v| v * 1e160).collect();
    let v2_hi: Vec<f64> = v2_b.iter().map(|&v| v * 1e160).collect();
    let mv_hi = mv_num_sheet("pca-1e160", &[("V1", &v1_hi), ("V2", &v2_hi)]);
    let rs_hi = run_kind(
        &mv_hi,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: false,
            parallel_analysis_seed: Some(42),
            pcr_outcome_column: None,
            retention_rule: PcaRetentionRule::default(),
            emit_extra_matrices: true,
        }),
    )
    .expect("1e160 PCA sheet");
    let eig_tab = rs_hi.tabs.iter().find(|t| t.id == "pca-eigenvalues").expect("pca-eigenvalues");
    assert!(matches!(&eig_tab.rows[0][0], ResultCell::Text(s) if s == "Exceeds f64 range"));

    // 5. PCR separated-scale back-transformed SE preserves non-zero SE & scale-invariant t/P at X~1e165 and Y~1e-165.
    let y_pcr = [3.1, 5.4, 6.8, 9.2, 11.1, 13.4, 14.9, 17.3, 19.2, 21.0];
    let p1 = [1.0, 2.2, 2.9, 4.1, 5.0, 6.2, 7.1, 7.8, 9.1, 10.2];
    let p2 = [2.1, 1.8, 3.5, 3.0, 5.4, 4.7, 7.5, 6.6, 9.4, 8.5];
    let run_pcr = |id: &str, xs: f64, ys: f64| {
        let s1: Vec<f64> = p1.iter().map(|&v| v * xs).collect();
        let s2: Vec<f64> = p2.iter().map(|&v| v * xs).collect();
        let sy: Vec<f64> = y_pcr.iter().map(|&v| v * ys).collect();
        let mv = mv_num_sheet(id, &[("X1", &s1), ("X2", &s2), ("Y", &sy)]);
        run_kind(
            &mv,
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: Some(2),
                retention_rule: PcaRetentionRule::default(),
                emit_extra_matrices: false,
            }),
        )
        .unwrap()
    };
    let pcr_base = run_pcr("pcr-base", 1.0, 1.0);
    let base_pred = pcr_base.tabs.iter().find(|t| t.id == "pcr-predictors").unwrap();
    let base_se1 = base_pred.rows[1][1].as_f64().unwrap();
    let base_t1 = base_pred.rows[1][2].as_f64().unwrap();
    for (tag, xs, ys) in [("x1e165", 1e165_f64, 1.0_f64), ("y1e-165", 1.0_f64, 1e-165_f64)] {
        let rs = run_pcr(tag, xs, ys);
        let pred = rs.tabs.iter().find(|t| t.id == "pcr-predictors").unwrap();
        let se1 = pred.rows[1][1].as_f64().expect("PCR predictor SE must be finite");
        let t1 = pred.rows[1][2].as_f64().expect("PCR predictor t must be finite");
        assert!(se1 > 0.0, "{tag}: PCR back-transformed SE underflowed to 0");
        assert_approx_eq(t1, base_t1, 1e-8, 1e-8, &format!("{tag} PCR predictor t"));
        assert_approx_eq(se1 * (xs / ys), base_se1, 1e-8, 1e-8, &format!("{tag} PCR predictor scaled SE"));
    }
}

#[test]
fn pca_and_pcr_collinear_zero_signal_filters_null_space_svd_dust() {
    use curvebook_doc::{AnalysisKind, MultivariateSpec, PcaRetentionRule};
    use curvebook_math::DenseMatrix;

    // Exact rank-1 collinear predictors X2 = 0.3 * X1 with strictly orthogonal zero-signal Y.
    let x1 = [1.0_f64, 2.0, 3.0, 4.0, 5.0, 6.0];
    let x2: Vec<f64> = x1.iter().map(|&v| 0.3 * v).collect();
    let y = [5.0_f64, -1.0, -4.0, -4.0, -1.0, 5.0];
    let flat_x: Vec<f64> = x1.iter().zip(&x2).flat_map(|(&a, &b)| [a, b]).collect();
    let x_mat = DenseMatrix::from_row_major(6, 2, flat_x).unwrap();
    let labels = vec![String::from("X1"), String::from("X2")];

    for standardize in [true, false] {
        let pca = pca_analysis(&x_mat, &labels, standardize, None).unwrap();
        assert_eq!(pca.eigenvalues[1], 0.0, "standardize={standardize}: null-space eigenvalue must be 0");
        assert_eq!(pca.variance_proportion[1], 0.0, "standardize={standardize}: null-space variance proportion must be 0");
        assert!(pca.scores.iter().all(|row| row[1] == 0.0), "standardize={standardize}: null-space PC2 scores must be 0");

        let mv = mv_num_sheet(&format!("pcr-collinear-null-{standardize}"), &[("X1", &x1), ("X2", &x2), ("Y", &y)]);
        let res = run_kind(
            &mv,
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize,
                parallel_analysis_seed: None,
                pcr_outcome_column: Some(2),
                retention_rule: PcaRetentionRule::SelectAll,
                emit_extra_matrices: false,
            }),
        )
        .unwrap();

        let summary = tab_by_id(&res, "pcr-summary");
        let cell_val = |cell: &curvebook_doc::ResultCell| match cell {
            curvebook_doc::ResultCell::Number { value, .. } => Some(*value),
            curvebook_doc::ResultCell::Integer(v) => Some(*v as f64),
            curvebook_doc::ResultCell::PValue { raw, .. } => Some(*raw),
            _ => None,
        };
        let get_sum = |needle: &str| {
            summary
                .row_labels
                .iter()
                .zip(&summary.rows)
                .find(|(lbl, _)| lbl.as_str() == needle)
                .and_then(|(_, row)| cell_val(&row[0]))
                .unwrap_or_else(|| panic!("missing summary row {needle}"))
        };
        assert_eq!(get_sum("Retained components (k)"), 1.0, "standardize={standardize}: null-space PC2 must not be retained in PCR");
        assert!(get_sum("R squared") < 1e-12, "standardize={standardize}: zero-signal collinear PCR fabricated R²={}", get_sum("R squared"));
        let f_p = get_sum("F P value");
        assert!(f_p > 0.99, "standardize={standardize}: zero-signal collinear PCR fabricated spurious P={f_p}");

        let pred = tab_by_id(&res, "pcr-predictors");
        for idx in [1_usize, 2_usize] {
            let est = pred.rows[idx][0].as_f64().expect("finite predictor estimate");
            let se = pred.rows[idx][1].as_f64().expect("finite predictor SE");
            let p_pred = cell_val(&pred.rows[idx][3]).expect("finite predictor P");
            assert!(est.abs() < 1e-10, "standardize={standardize}: predictor {idx} fabricated huge slope {est:e}");
            assert!(se > 0.0 && se.is_finite(), "standardize={standardize}: predictor {idx} SE invalid: {se}");
            assert!(p_pred > 0.99, "standardize={standardize}: predictor {idx} fabricated spurious P={p_pred}");
        }
    }
}

/// Exact analytical verification of Fisher (1921) Pearson CIs, Bonett & Wright (2000) Spearman CIs
/// (including ties and custom 99.9% confidence level), tiny samples (`n = 3`), perfect collinearity,
/// pair/matrix parity, and explicit naming of constant variables (`SC-A1.5`, `SC-A1.6`).
#[test]
fn correlation_cis_and_named_constants_parity() {
    use curvebook_doc::{CiBound, CorrelationMethod, ResultCell};
    use curvebook_math::ConfidenceLevel;
    use curvebook_math::dist::norm_two_sided_isf;
    use curvebook_stats_multivariate::multivariate::{
        CorrelationUndefinedReason, correlation_matrix_with_method_and_confidence, pearson_correlation, run_multivariate_analysis,
        spearman_correlation_with_confidence,
    };

    let conf999 = ConfidenceLevel::new(99.9).expect("99.9%");
    let z999 = norm_two_sided_isf(conf999.alpha()).expect("z_crit");

    let x = [1.0, 2.0, 2.0, 4.0, 5.0, 6.0, 8.0, 9.0];
    let y = [2.0, 3.0, 5.0, 4.0, 7.0, 8.0, 6.0, 10.0];
    let p_pair = pearson_correlation(&x, &y, conf999).expect("pearson pair");
    let (p_lo, p_hi) = p_pair.ci.expect("pearson 99.9% CI");
    let z_r = p_pair.r.atanh();
    let se_r = 1.0 / (5.0_f64).sqrt();
    assert_close(p_lo, (z_r - z999 * se_r).tanh(), 1e-12, "fisher lo");
    assert_close(p_hi, (z_r + z999 * se_r).tanh(), 1e-12, "fisher hi");

    let s_pair = spearman_correlation_with_confidence(&x, &y, conf999).expect("spearman pair with ties");
    let (s_lo, s_hi) = s_pair.ci.expect("spearman 99.9% CI");
    let z_rho = s_pair.r.atanh();
    let se_bw = ((1.0 + 0.5 * s_pair.r * s_pair.r) / 5.0).sqrt();
    assert_close(s_lo, (z_rho - z999 * se_bw).tanh(), 1e-12, "bonett-wright lo");
    assert_close(s_hi, (z_rho + z999 * se_bw).tanh(), 1e-12, "bonett-wright hi");

    // n = 3 and |r| = 1 / |rho| = 1 omit CIs.
    assert!(pearson_correlation(&[1.0, 2.0, 3.0], &[2.0, 5.0, 4.0], conf999).expect("n=3").ci.is_none());
    assert!(spearman_correlation_with_confidence(&[1.0, 2.0, 3.0], &[2.0, 5.0, 4.0], conf999).expect("sp n=3").ci.is_none());
    assert!(pearson_correlation(&[1.0, 2.0, 3.0, 4.0], &[2.0, 4.0, 6.0, 8.0], conf999).expect("|r|=1").ci.is_none());
    assert!(spearman_correlation_with_confidence(&[1.0, 2.0, 3.0, 4.0], &[2.0, 4.0, 6.0, 8.0], conf999).expect("|rho|=1").ci.is_none());

    // Matrix parity + constant-variable naming (global, both, complete-pair-only, and single non-missing n=1).
    let xo: Vec<Option<f64>> = x.iter().copied().map(Some).collect();
    let yo: Vec<Option<f64>> = y.iter().copied().map(Some).collect();
    let flat: Vec<Option<f64>> = vec![Some(5.0); 8];
    let pair_only = [Some(1.0), Some(1.0), Some(1.0), Some(1.0), None, None, None, None];
    let mask_x = [Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(9.0), Some(10.0), Some(11.0), Some(12.0)];
    let single: Vec<Option<f64>> = vec![Some(7.0), None, None, None, None, None, None, None];
    let cols: Vec<(&str, &[Option<f64>])> =
        vec![("X", &xo), ("Y", &yo), ("Flat", &flat), ("Single", &single), ("PairConst", &pair_only), ("MaskX", &mask_x)];
    let mat_s = correlation_matrix_with_method_and_confidence(&cols, CorrelationMethod::Spearman, conf999).expect("matrix");
    assert_eq!(mat_s.ci_matrix[0][1], s_pair.ci);
    assert!(
        matches!(&mat_s.undefined_reasons[0][2], Some(CorrelationUndefinedReason::ConstantVariables { variables, across_complete_pairs: false }) if variables == &vec!["Flat".to_owned()])
    );
    assert!(matches!(&mat_s.undefined_reasons[0][3], Some(CorrelationUndefinedReason::InsufficientPairs { n: 1 })));
    assert!(
        matches!(&mat_s.undefined_reasons[4][5], Some(CorrelationUndefinedReason::ConstantVariables { variables, across_complete_pairs: false }) if variables == &vec!["PairConst".to_owned()])
    );

    // Sheet emission check: corr-matrix-ci tab at 99.9% with Marginal label + named constant variable.
    let mut mv = curvebook_doc::MultipleVariablesTable::new(6, 8).expect("mv");
    let data = [
        ("X", [1.0, 2.0, 2.0, 4.0, 5.0, 6.0, 8.0, 9.0]),
        ("Y", [2.0, 3.0, 5.0, 4.0, 7.0, 8.0, 6.0, 10.0]),
        ("Perf", [10.0, 20.0, 20.0, 40.0, 50.0, 60.0, 80.0, 90.0]),
        ("Tiny", [1.0, 3.0, 2.0, f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN]),
        ("Flat", [5.0; 8]),
        ("VaryGlobal", [1.0, 1.0, 1.0, 1.0, 99.0, 99.0, 99.0, 99.0]),
    ];
    for (c, (name, vals)) in data.iter().enumerate() {
        mv.variables[c].title = (*name).to_owned();
        mv.variables[c].role = curvebook_doc::VariableRole::Continuous;
        for (r, &v) in vals.iter().enumerate() {
            if v.is_finite() {
                mv.variables[c].cells[r] = curvebook_doc::Cell::number(v);
            }
        }
    }
    // Truncate Tiny's partner overlap for VaryGlobal so VaryGlobal varies globally yet is constant across complete pairs with Tiny.
    let sheet = curvebook_doc::DataSheet::new("mv-ci", "CorrCI", curvebook_doc::TableArchetype::MultipleVariables(mv)).expect("sheet");
    let mut spec = curvebook_doc::AnalysisSpec::new(
        "r-ci",
        "mv-ci",
        curvebook_doc::AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::CorrelationMatrix {
            spearman_rank: true,
            method: Some(CorrelationMethod::Spearman),
        }),
    )
    .expect("spec");
    spec.confidence_level = conf999;
    let rs = run_multivariate_analysis(
        &sheet,
        &spec,
        &curvebook_doc::MultivariateSpec::CorrelationMatrix { spearman_rank: true, method: Some(CorrelationMethod::Spearman) },
    )
    .expect("run");
    let ci_tab = tab_by_id(&rs, "corr-matrix-ci");
    assert!(ci_tab.title.contains("99.9%") && ci_tab.title.to_lowercase().contains("marginal"));
    assert!(
        matches!(ci_tab.rows[0][4], ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } if (lo - s_lo).abs() < 1e-12 && (hi - s_hi).abs() < 1e-12)
    );
    let notes: Vec<String> = ci_tab
        .rows
        .iter()
        .filter_map(|r| match r.get(5) {
            Some(ResultCell::Text(s)) => Some(s.clone()),
            _ => None,
        })
        .collect();
    assert!(notes.iter().any(|n| n.contains("Undefined at |rho| = 1")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("Undefined (n < 4)")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("Flat is constant")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("VaryGlobal is constant across complete pairs")), "{notes:?}");
    let chk = rs.checklist.iter().find(|c| c.assumption == "Pairwise sample sizes & multiplicity").expect("chk");
    assert!(chk.explanation.contains("Flat"), "{}", chk.explanation);
    assert!(chk.explanation.contains("across complete pairs"), "{}", chk.explanation);
}
