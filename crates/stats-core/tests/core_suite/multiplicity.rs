//! D1 oracle, domain-validation, and property-based tests for `curvebook_stats_core::multiplicity`.

use curvebook_doc::{MultiplicityMethod, MultiplicitySpec};
use curvebook_math::dist::{dunnett_two_sided_p, f_sf, max_studentized_range_sf, student_t_two_sided_p, studentized_range_sf};
use curvebook_stats_core::StatsError;
use curvebook_stats_core::multiplicity::{
    GroupComparisonInput, MultiplicityProcedure, adjust_benjamini_hochberg, adjust_benjamini_yekutieli, adjust_bonferroni, adjust_hochberg,
    adjust_holm_bonferroni, adjust_holm_sidak, adjust_hommel, adjust_p_values, adjust_sidak, adjust_two_stage_bky, compare_dunn_ranks,
    compare_groups_pairwise, compare_groups_with_procedure, linear_trend_test, try_adjust_p_values,
};
use curvebook_testkit::oracle::CaseFile;
use curvebook_testkit::{assert_approx_eq, assert_close};
use proptest::prelude::*;

fn load_published_posthoc_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/posthoc_multiplicity_published.json",
        include_str!("../../../stats/tests/oracles/posthoc_multiplicity_published.json"),
    )
    .expect("valid published post-hoc/multiplicity oracle case file")
}

fn load_ancova_posthoc_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/ancova_posthoc_oracles.json",
        include_str!("../../../stats/tests/oracles/ancova_posthoc_oracles.json"),
    )
    .expect("valid R 4.6.1 ANCOVA/post-hoc oracle case file")
}

fn group_input(index: usize, label: &str, n: f64, mean: f64, sd: f64) -> GroupComparisonInput {
    GroupComparisonInput { index, label: label.to_owned(), n, mean, sd }
}

fn welch_se_and_df(a: &GroupComparisonInput, b: &GroupComparisonInput) -> (f64, f64) {
    let va = (a.sd * a.sd) / a.n;
    let vb = (b.sd * b.sd) / b.n;
    let v = va + vb;
    let se = v.sqrt();
    let denom = (va * va) / (a.n - 1.0) + (vb * vb) / (b.n - 1.0);
    (se, (v * v) / denom)
}

#[test]
fn bky_2006_def6_and_r_padjust_oracles() {
    let pub_oracles = load_published_posthoc_oracles();
    let bky_case = pub_oracles.case("bky_2006_def6_ten_discoveries").unwrap();
    let raw_bky = bky_case.input_f64_vec(&pub_oracles.file, "raw_p").unwrap();
    let bky = adjust_two_stage_bky(&raw_bky, 0.05);
    pub_oracles.assert_case(
        "bky_2006_def6_ten_discoveries",
        &[("discovery_count", bky.iter().filter(|&&q| q <= 0.05).count().into()), ("last_q", bky[9].into())],
    );
    assert_eq!(try_adjust_p_values(&raw_bky, MultiplicityProcedure::TwoStageBkyFdr, 0.05).unwrap(), (bky, true));

    // R 4.6.1 `stats::p.adjust` on unsorted vector with ties and Neuhaus (1992) scrambled matrix.
    let tool_oracles = load_ancova_posthoc_oracles();
    let raw_ties = tool_oracles.case("p_adjust_unsorted_with_ties").unwrap().input_f64_vec(&tool_oracles.file, "raw").unwrap();
    tool_oracles.assert_case(
        "p_adjust_unsorted_with_ties",
        &[
            ("bonferroni", adjust_bonferroni(&raw_ties).into()),
            ("holm", adjust_holm_bonferroni(&raw_ties).into()),
            ("bh", adjust_benjamini_hochberg(&raw_ties).into()),
            ("by", adjust_benjamini_yekutieli(&raw_ties).into()),
        ],
    );

    let pub_case = pub_oracles.case("bh_1995_neuhaus_1992_discoveries").unwrap();
    let sorted = pub_case.input_f64_vec(&pub_oracles.file, "sorted_p").unwrap();
    let perm = pub_case.input_usize_vec(&pub_oracles.file, "perm").unwrap();
    let raw_neuhaus: Vec<f64> = perm.iter().map(|&i| sorted[i]).collect();
    tool_oracles.assert_case(
        "p_adjust_neuhaus_1992_scrambled",
        &[
            ("bonferroni", adjust_bonferroni(&raw_neuhaus).into()),
            ("holm", adjust_holm_bonferroni(&raw_neuhaus).into()),
            ("bh", adjust_benjamini_hochberg(&raw_neuhaus).into()),
            ("by", adjust_benjamini_yekutieli(&raw_neuhaus).into()),
        ],
    );

    // ANOVA-only procedures rejected by try_adjust_p_values; legacy adjust_p_values falls back cleanly.
    let raw3 = [0.01, 0.02, 0.04];
    for proc in [
        MultiplicityProcedure::TukeyKramer,
        MultiplicityProcedure::NewmanKeuls,
        MultiplicityProcedure::Dunnett { control_column: 0 },
        MultiplicityProcedure::DunnettT3,
        MultiplicityProcedure::GamesHowell,
        MultiplicityProcedure::DunnRankSum,
        MultiplicityProcedure::LinearTrend,
        MultiplicityProcedure::TamhaneT2,
    ] {
        assert!(matches!(try_adjust_p_values(&raw3, proc, 0.05), Err(StatsError::IncompatibleAnalysisSpec { .. })));
    }
    assert_close(adjust_p_values(&raw3, MultiplicityProcedure::TukeyKramer, 0.05).0[0], 0.03, 1e-12, "adjust_p_values Tukey->Bonf");
    assert_close(adjust_p_values(&raw3, MultiplicityProcedure::TamhaneT2, 0.05).0[0], 1.0 - 0.99_f64.powi(3), 1e-12, "adjust_p_values T2->Sidak");
}

#[test]
fn multiplicity_domain_validation_and_zero_variance() {
    let vg = vec![group_input(0, "A", 5.0, 10.0, 1.5), group_input(1, "B", 5.0, 12.0, 1.5), group_input(2, "C", 5.0, 15.0, 1.5)];
    for bad_mse in [-1.0, f64::NAN, f64::INFINITY] {
        for proc in [
            MultiplicityProcedure::Bonferroni,
            MultiplicityProcedure::TukeyKramer,
            MultiplicityProcedure::NewmanKeuls,
            MultiplicityProcedure::Dunnett { control_column: 0 },
        ] {
            assert!(matches!(
                compare_groups_with_procedure(&vg, bad_mse, 12.0, proc, 0.05, true),
                Err(StatsError::InvalidParameter { name: "mse", .. })
            ));
        }
    }
    for bad_df in [0.0, -2.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            compare_groups_with_procedure(&vg, 0.0, bad_df, MultiplicityProcedure::TukeyKramer, 0.05, true),
            Err(StatsError::InvalidParameter { name: "df_error", .. })
        ));
    }
    for wp in [MultiplicityProcedure::GamesHowell, MultiplicityProcedure::TamhaneT2, MultiplicityProcedure::DunnettT3] {
        assert!(compare_groups_with_procedure(&vg, 0.0, 0.0, wp, 0.05, true).is_ok());
    }
    for (bad_g, field) in [
        (vec![group_input(0, "A", 0.0, 10.0, 1.5), vg[1].clone()], "group_n"),
        (vec![group_input(0, "A", 5.0, f64::NAN, 1.5), vg[1].clone()], "group_mean"),
        (vec![group_input(0, "A", 5.0, 10.0, -1.0), vg[1].clone()], "group_sd"),
        (vec![group_input(0, "A", 5.0, 10.0, f64::NAN), vg[1].clone()], "group_sd"),
    ] {
        assert!(
            matches!(compare_groups_with_procedure(&bad_g, 2.0, 8.0, MultiplicityProcedure::Bonferroni, 0.05, true), Err(StatsError::InvalidParameter { name, .. }) if name == field)
        );
    }
    assert!(matches!(
        compare_groups_with_procedure(&vg, 1.0, 12.0, MultiplicityProcedure::DunnRankSum, 0.05, true),
        Err(StatsError::InvalidParameter { .. })
    ));
    assert!(matches!(
        compare_dunn_ranks(&[(0, "A".into()), (1, "B".into())], &[0, 5], &[3.0, 8.0], 5, 0.0, &MultiplicitySpec::default()),
        Err(StatsError::InvalidParameter { name: "group_n", .. })
    ));
    assert!(matches!(
        linear_trend_test(&[group_input(0, "A", 5.0, f64::NAN, 1.5), vg[1].clone()], 2.0, 8.0),
        Err(StatsError::InvalidParameter { name: "group_mean", .. })
    ));
}

#[test]
fn multiplicity_zero_variance_and_nan_preservation() {
    // Zero-variance post-hoc infinity and NaN/Inf preservation.
    let zg = vec![group_input(0, "G0", 4.0, 10.0, 0.0), group_input(1, "G1", 4.0, 12.0, 0.0), group_input(2, "G2", 4.0, 12.0, 0.0)];
    for proc in [
        MultiplicityProcedure::None,
        MultiplicityProcedure::TukeyKramer,
        MultiplicityProcedure::Sidak,
        MultiplicityProcedure::Bonferroni,
        MultiplicityProcedure::HolmSidak,
        MultiplicityProcedure::HolmBonferroni,
        MultiplicityProcedure::Hochberg,
        MultiplicityProcedure::Hommel,
        MultiplicityProcedure::Dunnett { control_column: 0 },
        MultiplicityProcedure::DunnettT3,
        MultiplicityProcedure::GamesHowell,
        MultiplicityProcedure::TamhaneT2,
        MultiplicityProcedure::FisherLsd,
        MultiplicityProcedure::Scheffe,
        MultiplicityProcedure::NewmanKeuls,
        MultiplicityProcedure::BenjaminiHochbergFdr,
        MultiplicityProcedure::BenjaminiYekutieliFdr,
        MultiplicityProcedure::TwoStageBkyFdr,
    ] {
        for r in compare_groups_with_procedure(&zg, 0.0, 9.0, proc, 0.05, true).unwrap() {
            if r.mean_diff.abs() > 0.0 {
                assert!(r.statistic.is_infinite() && r.raw_p == 0.0 && r.adjusted_p_or_q == 0.0 && r.significant);
            } else {
                assert_eq!(r.statistic, 0.0);
                assert_eq!(r.raw_p, 1.0);
                assert!(!r.significant);
                if matches!(proc, MultiplicityProcedure::TwoStageBkyFdr) {
                    assert_close(r.adjusted_p_or_q, 0.35, 1e-12, "BKY zero-var equal");
                }
            }
        }
    }

    let mixed = [0.01, f64::NAN, 0.04, f64::INFINITY, f64::NEG_INFINITY];
    let fin = [0.01, 0.04];
    for (got, want) in [
        (adjust_bonferroni(&mixed), adjust_bonferroni(&fin)),
        (adjust_sidak(&mixed), adjust_sidak(&fin)),
        (adjust_holm_bonferroni(&mixed), adjust_holm_bonferroni(&fin)),
        (adjust_holm_sidak(&mixed), adjust_holm_sidak(&fin)),
        (adjust_benjamini_hochberg(&mixed), adjust_benjamini_hochberg(&fin)),
        (adjust_benjamini_yekutieli(&mixed), adjust_benjamini_yekutieli(&fin)),
        (adjust_two_stage_bky(&mixed, 0.05), adjust_two_stage_bky(&fin, 0.05)),
    ] {
        assert_approx_eq(got[0], want[0], 1e-15, 1e-12, "RV-02[0]");
        assert_approx_eq(got[2], want[1], 1e-15, 1e-12, "RV-02[2]");
        assert!(got[1].is_nan() && got[3].is_nan() && got[4].is_nan());
    }
    assert!(adjust_p_values(&[f64::NAN, f64::NAN], MultiplicityProcedure::HolmSidak, 0.05).0.iter().all(|v| v.is_nan()));
}

#[test]
fn bky_sub_1e6_welch_posthoc_scaling_and_scalar_studentized_range_sf() {
    let q = 1e-7_f64;
    let mut raw_p = vec![9.5e-8; 9];
    let mut strong = vec![1e-9; 5];
    raw_p.push(0.5);
    strong.extend([0.5; 5]);
    let exp_first = (10.0 * 9.5e-8 / 9.0) * (1.0 + q);
    for &v in &adjust_two_stage_bky(&raw_p, q)[..9] {
        assert_close(v, exp_first, 1e-18, "BKY q=1e-7");
        assert!(v > q);
    }
    for &v in &adjust_two_stage_bky(&strong, q)[..5] {
        assert_close(v, 1e-9 * (1.0 + q), 1e-20, "BKY strong q=1e-7");
        assert!(v <= q);
    }
    for bad_q in [0.0, -0.05, 1.0, 1.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let out = adjust_two_stage_bky(&raw_p, bad_q);
        assert!(out.len() == raw_p.len() && out.iter().all(|v| v.is_nan()));
    }

    let n1 = [group_input(0, "G1", 1.0, 10.0, 0.0), group_input(1, "G2", 1.0, 11.0, 0.0), group_input(2, "G3", 5.0, 12.0, 1.0)];
    let huge = [group_input(0, "A", 20.0, 0.0, 1e100), group_input(1, "B", 20.0, 1e100, 1e100)];
    let tiny = [group_input(0, "A", 20.0, 0.0, 1e-100), group_input(1, "B", 20.0, 1e-100, 1e-102)];
    let exp_se = 1e100 * (2.0_f64 / 20.0).sqrt();
    let exp_df = (1.0 + 1e-4_f64).powi(2) / (1.0 / 19.0 + 1e-8_f64 / 19.0);
    for proc in [MultiplicityProcedure::GamesHowell, MultiplicityProcedure::TamhaneT2, MultiplicityProcedure::DunnettT3] {
        assert!(matches!(
            compare_groups_with_procedure(&n1, 1.0, 4.0, proc, 0.05, true),
            Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
        ));
        let rh = compare_groups_with_procedure(&huge, 0.0, 1.0, proc, 0.05, true).unwrap();
        assert!(rh[0].df == 38.0 && (rh[0].se_diff - exp_se).abs() / exp_se < 1e-12);
        assert_close(compare_groups_with_procedure(&tiny, 0.0, 1.0, proc, 0.05, true).unwrap()[0].df, exp_df, 1e-10, "tiny Welch df");
    }
    assert!(matches!(
        compare_groups_with_procedure(
            &[group_input(0, "A", 1.5, 1.0, 0.5), group_input(1, "B", 5.0, 2.0, 0.5)],
            1.0,
            4.0,
            MultiplicityProcedure::GamesHowell,
            0.05,
            false
        ),
        Err(StatsError::InsufficientSampleSize { required: 2, .. })
    ));

    let d_lbl = [(0, "G1".into()), (1, "G2".into()), (2, "G3".into())];
    let d_tuk = compare_dunn_ranks(
        &d_lbl,
        &[5, 5, 5],
        &[3.0, 8.0, 13.0],
        15,
        0.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::TukeyHsd,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    assert!(d_tuk.iter().any(|d| d.raw_p < 0.99 && d.adjusted_p_or_q > d.raw_p));
    let d_dun = compare_dunn_ranks(
        &d_lbl,
        &[5, 5, 5],
        &[3.0, 8.0, 13.0],
        15,
        0.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 0 },
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    assert_eq!(d_dun.len(), 2);
    assert!(matches!(
        compare_dunn_ranks(
            &d_lbl,
            &[5, 5, 5],
            &[3.0, 8.0, 13.0],
            15,
            0.0,
            &MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 3 },
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            }
        ),
        Err(StatsError::InvalidParameter { .. })
    ));

    let g = vec![
        group_input(0, "G1", 10.0, 1.1, 6.0),
        group_input(1, "G2", 11.4, 1.8, 7.0),
        group_input(2, "G3", 13.9, 0.9, 5.0),
        group_input(3, "G4", 18.2, 2.3, 8.0),
        group_input(4, "G5", 22.5, 1.4, 6.0),
    ];
    let df_pool = 27.0;
    let mse = 2.4;
    let tukey = compare_groups_with_procedure(&g, mse, df_pool, MultiplicityProcedure::TukeyKramer, 0.05, true).unwrap();
    assert_eq!(tukey.len(), 10);
    for row in &tukey {
        let scalar_p = studentized_range_sf(row.statistic, g.len(), row.df).unwrap();
        assert_approx_eq(row.adjusted_p_or_q, scalar_p, 1e-14, 1e-11, "one-way Tukey vs scalar");
    }
    let gh = compare_groups_with_procedure(&g, 0.0, 1.0, MultiplicityProcedure::GamesHowell, 0.05, true).unwrap();
    for row in &gh {
        let scalar_p = studentized_range_sf(row.statistic, g.len(), row.df).unwrap();
        assert_approx_eq(row.adjusted_p_or_q, scalar_p, 1e-14, 1e-11, "Games-Howell vs scalar");
    }
    let dt3 = compare_groups_with_procedure(&g, 0.0, 1.0, MultiplicityProcedure::DunnettT3, 0.05, true).unwrap();
    let m = g.len() * (g.len() - 1) / 2;
    for row in &dt3 {
        let scalar_p = max_studentized_range_sf(std::f64::consts::SQRT_2 * row.statistic.abs(), m, 2, row.df).unwrap();
        assert_approx_eq(row.adjusted_p_or_q, scalar_p, 1e-14, 1e-11, "Dunnett T3 vs scalar");
    }
}

#[test]
fn multiplicity_raw_p_is_genuine_unadjusted_pairwise_p_for_tukey_dunnett_games_howell_and_t3() {
    let pooled_groups = vec![
        GroupComparisonInput { index: 0, label: String::from("Ctrl"), n: 5.0, mean: 10.0, sd: 2.0 },
        GroupComparisonInput { index: 1, label: String::from("Low"), n: 5.0, mean: 13.0, sd: 2.0 },
        GroupComparisonInput { index: 2, label: String::from("High"), n: 5.0, mean: 18.0, sd: 2.0 },
    ];
    let mse = 4.0;
    let df_error = 12.0;

    let tukey = compare_groups_with_procedure(&pooled_groups, mse, df_error, MultiplicityProcedure::TukeyKramer, 0.05, true).unwrap();
    assert_eq!(tukey.len(), 3);
    for row in &tukey {
        let se_diff = (mse * (1.0 / 5.0 + 1.0 / 5.0)).sqrt();
        let expected_raw_p = student_t_two_sided_p(row.mean_diff / se_diff, df_error).unwrap();
        let expected_adj_p = studentized_range_sf(row.mean_diff.abs() / (se_diff * std::f64::consts::FRAC_1_SQRT_2), 3, df_error).unwrap();
        assert_approx_eq(row.raw_p, expected_raw_p, 1e-12, 1e-12, "Tukey raw_p = unadjusted Student t");
        assert_approx_eq(row.adjusted_p_or_q, expected_adj_p, 1e-10, 1e-10, "Tukey adjusted_p");
        assert!(row.raw_p < row.adjusted_p_or_q, "Tukey raw_p ({}) must be < adjusted ({})", row.raw_p, row.adjusted_p_or_q);
    }

    let dunnett =
        compare_groups_with_procedure(&pooled_groups, mse, df_error, MultiplicityProcedure::Dunnett { control_column: 0 }, 0.05, true).unwrap();
    assert_eq!(dunnett.len(), 2);
    let treat_ns = [5.0, 5.0];
    for row in &dunnett {
        let se_diff = (mse * (1.0 / 5.0 + 1.0 / 5.0)).sqrt();
        let t_val = row.mean_diff / se_diff;
        let expected_raw_p = student_t_two_sided_p(t_val, df_error).unwrap();
        let expected_adj_p = dunnett_two_sided_p(t_val.abs(), df_error, 5.0, &treat_ns).unwrap();
        assert_approx_eq(row.raw_p, expected_raw_p, 1e-12, 1e-12, "Dunnett raw_p = unadjusted Student t");
        assert_approx_eq(row.adjusted_p_or_q, expected_adj_p, 1e-10, 1e-10, "Dunnett adjusted_p");
        assert!(row.raw_p < row.adjusted_p_or_q, "Dunnett raw_p ({}) must be < adjusted ({})", row.raw_p, row.adjusted_p_or_q);
    }

    let welch_groups = vec![
        GroupComparisonInput { index: 0, label: String::from("A"), n: 6.0, mean: 10.0, sd: 1.2 },
        GroupComparisonInput { index: 1, label: String::from("B"), n: 8.0, mean: 13.5, sd: 3.0 },
        GroupComparisonInput { index: 2, label: String::from("C"), n: 5.0, mean: 16.0, sd: 1.8 },
    ];
    let gh = compare_groups_with_procedure(&welch_groups, 0.0, 0.0, MultiplicityProcedure::GamesHowell, 0.05, true).unwrap();
    let t3 = compare_groups_with_procedure(&welch_groups, 0.0, 0.0, MultiplicityProcedure::DunnettT3, 0.05, true).unwrap();
    let pair_defs = [(0usize, 1usize), (0, 2), (1, 2)];
    for (idx, &(i, j)) in pair_defs.iter().enumerate() {
        let (se, df_w) = welch_se_and_df(&welch_groups[i], &welch_groups[j]);
        let diff = welch_groups[i].mean - welch_groups[j].mean;
        let expected_raw_p = student_t_two_sided_p(diff / se, df_w).unwrap();
        let expected_gh_adj = studentized_range_sf(diff.abs() / (se * std::f64::consts::FRAC_1_SQRT_2), 3, df_w).unwrap();

        assert_approx_eq(gh[idx].raw_p, expected_raw_p, 1e-12, 1e-12, "Games-Howell raw_p = unadjusted Welch t");
        assert_approx_eq(gh[idx].adjusted_p_or_q, expected_gh_adj, 1e-10, 1e-10, "Games-Howell adjusted_p");
        assert!(gh[idx].raw_p < gh[idx].adjusted_p_or_q);

        assert_approx_eq(t3[idx].raw_p, expected_raw_p, 1e-12, 1e-12, "Dunnett T3 raw_p = unadjusted Welch t");
        assert!(t3[idx].raw_p < t3[idx].adjusted_p_or_q);
    }

    // Unbalanced Dunnett (1955) with non-zero control_column.
    let unbal = vec![
        GroupComparisonInput { index: 0, label: String::from("T1"), n: 6.0, mean: 14.0, sd: 2.0 },
        GroupComparisonInput { index: 1, label: String::from("T2"), n: 5.0, mean: 16.5, sd: 2.0 },
        GroupComparisonInput { index: 2, label: String::from("Ctrl"), n: 8.0, mean: 11.0, sd: 2.0 },
        GroupComparisonInput { index: 3, label: String::from("T3"), n: 4.0, mean: 13.2, sd: 2.0 },
    ];
    let rows = compare_groups_with_procedure(&unbal, 4.0, 19.0, MultiplicityProcedure::Dunnett { control_column: 2 }, 0.05, true).unwrap();
    assert_eq!(rows.len(), 3);
    let unbal_ns = [6.0, 5.0, 4.0];
    for (row, &tn) in rows.iter().zip(unbal_ns.iter()) {
        let se_diff = (4.0_f64 * (1.0 / tn + 1.0 / 8.0)).sqrt();
        let t_val = row.mean_diff / se_diff;
        let expected_raw_p = student_t_two_sided_p(t_val, 19.0).unwrap();
        let expected_adj_p = dunnett_two_sided_p(t_val.abs(), 19.0, 8.0, &unbal_ns).unwrap();
        assert_approx_eq(row.raw_p, expected_raw_p, 1e-12, 1e-12, "Unbalanced Dunnett raw_p");
        assert_approx_eq(row.adjusted_p_or_q, expected_adj_p, 1e-10, 1e-10, "Unbalanced Dunnett adj_p");
        assert!(row.raw_p < row.adjusted_p_or_q);
    }
}

#[test]
fn linear_trend_test_zero_mse_and_published_maxwell_delaney_oracle() {
    let pub_oracles = load_published_posthoc_oracles();
    let tr_case_id = "maxwell_delaney_2004_ch6_linear_trend";
    let tr_case = pub_oracles.case(tr_case_id).unwrap();
    let tr_means = tr_case.input_f64_vec(&pub_oracles.file, "means").unwrap();
    let tr_ns = tr_case.input_f64_vec(&pub_oracles.file, "n").unwrap();
    let tr_mse = tr_case.input_f64(&pub_oracles.file, "mse").unwrap();
    let tr_df = tr_case.input_f64(&pub_oracles.file, "df_error").unwrap();
    let groups: Vec<GroupComparisonInput> = tr_means
        .iter()
        .zip(&tr_ns)
        .enumerate()
        .map(|(i, (&mean, &n))| GroupComparisonInput { index: i, label: format!("Dose{i}"), n, mean, sd: tr_mse.sqrt() })
        .collect();
    let tr = linear_trend_test(&groups, tr_mse, tr_df).unwrap();
    pub_oracles.assert_case(
        tr_case_id,
        &[("ss_trend", tr.ss_trend.into()), ("f_statistic", tr.f_statistic.into()), ("slope_estimate", tr.slope_estimate.into())],
    );
    assert_approx_eq(tr.p_value, f_sf(90.0, 1.0, 12.0).unwrap(), 1e-12, 1e-12, "Linear trend p");

    let zero_mse_groups = vec![
        GroupComparisonInput { index: 0, label: String::from("D0"), n: 4.0, mean: 10.0, sd: 0.0 },
        GroupComparisonInput { index: 1, label: String::from("D1"), n: 4.0, mean: 15.0, sd: 0.0 },
        GroupComparisonInput { index: 2, label: String::from("D2"), n: 4.0, mean: 20.0, sd: 0.0 },
    ];
    let tr_inf = linear_trend_test(&zero_mse_groups, 0.0, 9.0).unwrap();
    assert!(tr_inf.ss_trend > 0.0);
    assert!(tr_inf.f_statistic.is_infinite() && tr_inf.f_statistic.is_sign_positive());
    assert_eq!(tr_inf.p_value, 0.0);
    assert_approx_eq(tr_inf.slope_estimate, 5.0, 1e-12, 1e-12, "Zero-MSE trend slope");

    let flat_zero_mse = vec![
        GroupComparisonInput { index: 0, label: String::from("D0"), n: 4.0, mean: 10.0, sd: 0.0 },
        GroupComparisonInput { index: 1, label: String::from("D1"), n: 4.0, mean: 25.0, sd: 0.0 },
        GroupComparisonInput { index: 2, label: String::from("D2"), n: 4.0, mean: 10.0, sd: 0.0 },
    ];
    let tr_zero = linear_trend_test(&flat_zero_mse, 0.0, 9.0).unwrap();
    assert_eq!((tr_zero.ss_trend, tr_zero.f_statistic, tr_zero.p_value, tr_zero.slope_estimate), (0.0, 0.0, 1.0, 0.0));
}

#[test]
fn dunn_rank_sum_and_linear_trend_never_emit_silent_unadjusted_output() {
    let groups = vec![
        GroupComparisonInput { index: 0, label: String::from("G1"), n: 5.0, mean: 10.0, sd: 1.5 },
        GroupComparisonInput { index: 1, label: String::from("G2"), n: 5.0, mean: 13.0, sd: 1.5 },
        GroupComparisonInput { index: 2, label: String::from("G3"), n: 5.0, mean: 17.0, sd: 1.5 },
    ];
    assert_eq!(MultiplicityProcedure::from(MultiplicityMethod::LinearTrend), MultiplicityProcedure::LinearTrend);
    assert_eq!(MultiplicityProcedure::from(MultiplicityMethod::DunnRankSum), MultiplicityProcedure::DunnRankSum);

    for method in [MultiplicityMethod::DunnRankSum, MultiplicityMethod::LinearTrend] {
        let spec = MultiplicitySpec { method, threshold: 0.05, report_confidence_intervals: true, control_column: None, selected_pairs: None };
        assert!(matches!(compare_groups_pairwise(&groups, 2.25, 12.0, &spec), Err(StatsError::InvalidParameter { .. })));
    }

    let raw = [0.01, 0.04, 0.20];
    for proc in [MultiplicityProcedure::DunnRankSum, MultiplicityProcedure::LinearTrend] {
        let (adj, is_fdr) = adjust_p_values(&raw, proc, 0.05);
        assert!(!is_fdr);
        assert_approx_eq(adj[0], 0.03, 1e-12, 1e-12, "Bonferroni adj[0]");
        assert_approx_eq(adj[1], 0.12, 1e-12, 1e-12, "Bonferroni adj[1]");
        assert_approx_eq(adj[2], 0.60, 1e-12, 1e-12, "Bonferroni adj[2]");
    }

    let dunn_lt = compare_dunn_ranks(
        &[(0, String::from("G1")), (1, String::from("G2")), (2, String::from("G3"))],
        &[5, 5, 5],
        &[3.0, 8.0, 13.0],
        15,
        0.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::LinearTrend,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    for row in &dunn_lt {
        assert_approx_eq(row.adjusted_p_or_q, (row.raw_p * 3.0).min(1.0), 1e-12, 1e-12, "Dunn LinearTrend falls back to Bonferroni, not None");
    }
}

#[test]
fn dunnett_and_dunn_control_column_lookup_errors_on_missing_and_respects_sparse_indices() {
    let sparse_groups = vec![
        GroupComparisonInput { index: 1, label: String::from("Ctrl"), n: 5.0, mean: 10.0, sd: 1.5 },
        GroupComparisonInput { index: 3, label: String::from("Low"), n: 5.0, mean: 13.0, sd: 1.5 },
        GroupComparisonInput { index: 5, label: String::from("High"), n: 5.0, mean: 17.0, sd: 1.5 },
    ];
    assert!(matches!(
        compare_groups_with_procedure(&sparse_groups, 2.25, 12.0, MultiplicityProcedure::Dunnett { control_column: 0 }, 0.05, true),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));
    let ok_dunnett =
        compare_groups_with_procedure(&sparse_groups, 2.25, 12.0, MultiplicityProcedure::Dunnett { control_column: 3 }, 0.05, true).unwrap();
    assert_eq!(ok_dunnett.len(), 2);
    assert!(ok_dunnett.iter().all(|r| r.group_b == 3));

    let sparse_labels = [(1, String::from("Ctrl")), (3, String::from("Low")), (5, String::from("High"))];
    assert!(matches!(
        compare_dunn_ranks(
            &sparse_labels,
            &[5, 5, 5],
            &[3.0, 8.0, 13.0],
            15,
            0.0,
            &MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
        ),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));
    let ok_dunn = compare_dunn_ranks(
        &sparse_labels,
        &[5, 5, 5],
        &[3.0, 8.0, 13.0],
        15,
        0.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 3 },
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    assert_eq!(ok_dunn.len(), 2);
    assert!(ok_dunn.iter().all(|r| r.group_b == 3));
}

#[test]
fn count_subsets_sum_le_handles_large_usize_weights_without_overflow() {
    let half_plus_one = usize::MAX / 2 + 1;
    // Sum of two weights exceeds usize::MAX; cap = 10 < min_possible must yield 0.0 (not panic or wrap).
    assert_eq!(curvebook_stats_core::common::count_subsets_sum_le(&[half_plus_one, half_plus_one], 2, 10, 10_000), Some(0.0));
    assert_eq!(curvebook_stats_core::common::count_subsets_sum_le(&[usize::MAX - 1, usize::MAX], 2, usize::MAX, 10_000), Some(0.0));
    // Exact finite small weights still count properly.
    assert_eq!(curvebook_stats_core::common::count_subsets_sum_le(&[1, 2, 3, 4], 2, 5, 10_000), Some(4.0));
}

#[test]
fn sidak_small_alpha_ci_avoids_cancellation_and_dunnett_matches_loadings() {
    // 5 groups -> m = 10 pairs; small ci_alpha = 1e-10 tests cancellation-free Sidak alpha = -expm1(ln1p(-alpha) / m).
    let groups = vec![
        GroupComparisonInput { index: 0, label: "Ctrl".into(), mean: 10.0, sd: 1.5, n: 8.0 },
        GroupComparisonInput { index: 1, label: "T1".into(), mean: 13.0, sd: 1.8, n: 8.0 },
        GroupComparisonInput { index: 2, label: "T2".into(), mean: 15.0, sd: 1.4, n: 6.0 },
        GroupComparisonInput { index: 3, label: "T3".into(), mean: 11.5, sd: 1.6, n: 10.0 },
        GroupComparisonInput { index: 4, label: "T4".into(), mean: 14.2, sd: 1.7, n: 7.0 },
    ];
    let alpha_tiny = 1e-10_f64;
    let m = 10.0_f64;
    let expected_alpha_sidak = -((-alpha_tiny).ln_1p() / m).exp_m1();
    let expected_tc = curvebook_math::dist::student_t_two_sided_isf(expected_alpha_sidak, 34.0).expect("tc");

    let sidak_res = compare_groups_with_procedure(&groups, 2.5, 34.0, MultiplicityProcedure::Sidak, alpha_tiny, true).expect("sidak");
    for pair in &sidak_res {
        let (lo, hi) = pair.ci.expect("sidak CI");
        let half = 0.5 * (hi - lo);
        let expected_half = expected_tc * pair.se_diff;
        assert!((half - expected_half).abs() <= 1e-12 * expected_half, "Sidak CI half-width mismatch: got {half}, want {expected_half}");
    }

    let t2_res = compare_groups_with_procedure(&groups, 2.5, 34.0, MultiplicityProcedure::TamhaneT2, alpha_tiny, true).expect("tamhane T2");
    for pair in &t2_res {
        let (lo, hi) = pair.ci.expect("T2 CI");
        let expected_tc_pair = curvebook_math::dist::student_t_two_sided_isf(expected_alpha_sidak, pair.df).expect("tc pair");
        let half = 0.5 * (hi - lo);
        let expected_half = expected_tc_pair * pair.se_diff;
        assert!((half - expected_half).abs() <= 1e-12 * expected_half, "Tamhane T2 CI half-width mismatch: got {half}, want {expected_half}");
    }

    // Dunnett with precomputed loadings matches dunnett_two_sided_p_loadings and dunnett_two_sided_crit_loadings.
    let dun_res =
        compare_groups_with_procedure(&groups, 2.5, 34.0, MultiplicityProcedure::Dunnett { control_column: 0 }, 0.05, true).expect("dunnett");
    assert_eq!(dun_res.len(), 4);
    let loadings = curvebook_math::dist::dunnett_loadings_from_sizes(8.0, &[8.0, 6.0, 10.0, 7.0]).expect("loadings");
    let expected_dc = curvebook_math::dist::dunnett_two_sided_crit_loadings(0.05, 34.0, &loadings).expect("dc");
    for pair in &dun_res {
        let expected_p = curvebook_math::dist::dunnett_two_sided_p_loadings(pair.statistic.abs(), 34.0, &loadings).expect("p");
        assert!((pair.adjusted_p_or_q - expected_p).abs() <= 1e-14);
        let (lo, hi) = pair.ci.expect("dunnett CI");
        let half = 0.5 * (hi - lo);
        assert!((half - expected_dc * pair.se_diff).abs() <= 1e-12 * pair.se_diff);
    }
}

#[test]
fn compare_groups_with_procedure_holm_and_duncan_match_r_4_6_1() {
    use curvebook_math::sum::SummaryMoments;

    let tool_oracles = load_ancova_posthoc_oracles();
    let case = tool_oracles.case("one_way_anova_duncan_and_holm_4group").unwrap();
    let raw_groups = [
        ("A", case.input_f64_vec(&tool_oracles.file, "a").unwrap()),
        ("B", case.input_f64_vec(&tool_oracles.file, "b").unwrap()),
        ("C", case.input_f64_vec(&tool_oracles.file, "c").unwrap()),
        ("D", case.input_f64_vec(&tool_oracles.file, "d").unwrap()),
    ];

    let mut groups = Vec::with_capacity(raw_groups.len());
    let mut ss_within = 0.0_f64;
    let mut total_n = 0_usize;
    for (idx, (label, vals)) in raw_groups.iter().enumerate() {
        let m = SummaryMoments::from_slice(vals).unwrap();
        ss_within += m.css;
        total_n += vals.len();
        groups.push(group_input(idx, label, vals.len() as f64, m.mean, m.sample_sd().unwrap()));
    }
    let df_error = (total_n - raw_groups.len()) as f64;
    let mse = ss_within / df_error;

    let holm = compare_groups_with_procedure(&groups, mse, df_error, MultiplicityProcedure::HolmBonferroni, 0.05, true).unwrap();
    let duncan = compare_groups_with_procedure(&groups, mse, df_error, MultiplicityProcedure::Duncan, 0.05, true).unwrap();
    let holm_p: Vec<f64> = holm.iter().map(|r| r.adjusted_p_or_q).collect();
    let duncan_p: Vec<f64> = duncan.iter().map(|r| r.adjusted_p_or_q).collect();

    tool_oracles.assert_case("one_way_anova_duncan_and_holm_4group", &[("holm_p", holm_p.into()), ("duncan_p", duncan_p.into())]);
}

proptest! {
    #[test]
    fn prop_multiplicity_monotone_and_bounded(
        raw_p in prop::collection::vec(0.0_f64..=1.0_f64, 1..=30),
    ) {
        let holm = adjust_holm_bonferroni(&raw_p);
        let hochberg = adjust_hochberg(&raw_p);
        let hommel = adjust_hommel(&raw_p);
        let bonf = adjust_bonferroni(&raw_p);
        for ((&hm, &hb), (&hl, &bf)) in hommel.iter().zip(&hochberg).zip(holm.iter().zip(&bonf)) {
            prop_assert!(hm <= hb + 1e-12, "Hommel {hm} > Hochberg {hb}");
            prop_assert!(hb <= hl + 1e-12, "Hochberg {hb} > Holm {hl}");
            prop_assert!(hl <= bf + 1e-12, "Holm {hl} > Bonferroni {bf}");
        }
        let adjusted_sets = [
            (bonf, true),
            (adjust_sidak(&raw_p), true),
            (holm, true),
            (hochberg, true),
            (hommel, true),
            (adjust_holm_sidak(&raw_p), true),
            (adjust_benjamini_hochberg(&raw_p), true),
            (adjust_benjamini_yekutieli(&raw_p), true),
            (adjust_two_stage_bky(&raw_p, 0.05), false),
        ];
        for (adj, enforce_ge_raw) in &adjusted_sets {
            prop_assert_eq!(adj.len(), raw_p.len());
            for (&r, &a) in raw_p.iter().zip(adj.iter()) {
                prop_assert!((0.0..=1.0).contains(&a), "adjusted p out of [0,1]: {a}");
                if *enforce_ge_raw {
                    prop_assert!(a + 1e-15 >= r, "adjusted p {a} < raw p {r}");
                }
            }
            for i in 0..raw_p.len() {
                for j in 0..raw_p.len() {
                    if raw_p[i] <= raw_p[j] {
                        prop_assert!(adj[i] <= adj[j] + 1e-12, "monotonicity violated: p[i]={}<=p[j]={}, adj[i]={}>adj[j]={}", raw_p[i], raw_p[j], adj[i], adj[j]);
                    }
                }
            }
        }
    }
}
