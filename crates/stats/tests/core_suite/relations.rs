//! Metamorphic, invariance, method-agreement, and limit relation tests for `curvebook-stats` (`R28.10`).

use crate::common::col_sheet;
use curvebook_doc::{AnalysisKind, AnalysisSpec, BootstrapCiMethod, BootstrapCiSpec, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, SheetId};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{norm_cdf, norm_sf, student_t_cdf};
use curvebook_stats::anova::{kruskal_wallis_test, ordinary_one_way_anova};
use curvebook_stats::bootstrap::{bootstrap_one_sample_median, bootstrap_two_group_paired, bootstrap_two_group_unpaired};
use curvebook_stats::column::one_sample_t_test;
use curvebook_stats::run_analysis;
use curvebook_stats::two_group::{
    mann_whitney_u, one_sample_t_test_from_summary, paired_t_test, unpaired_t_test, welch_t_test, wilcoxon_matched_pairs,
};
use curvebook_testkit::{assert_approx_eq, assert_permutation_invariant, assert_scale_invariant, assert_shift_invariant};

fn conf(percent: f64) -> ConfidenceLevel {
    ConfidenceLevel::new(percent).unwrap()
}

#[test]
fn welch_matches_student_under_equal_variance_and_equal_size() {
    let base = [10.4, 11.8, 9.6, 12.2, 10.9, 11.5, 9.9, 12.5];
    for &delta in &[-2.4, -0.5, 0.0, 0.75, 3.1] {
        // Group B has the exact same size and exact same sample variance as Group A.
        let group_b: Vec<f64> = base.iter().rev().map(|&x| x + delta).collect();
        for &c in &[conf(90.0), conf(95.0), conf(99.0)] {
            let st = unpaired_t_test(&base, &group_b, true, c).unwrap();
            let wt = welch_t_test(&base, &group_b, true, c).unwrap();
            let tag = format!("delta={delta} conf={}", c.percent());
            assert_approx_eq(wt.t_statistic, st.t_statistic, 1e-12, 1e-12, &format!("{tag}: t"));
            assert_approx_eq(wt.df, st.df, 1e-12, 1e-12, &format!("{tag}: df"));
            assert_approx_eq(wt.p_value, st.p_value, 1e-12, 1e-12, &format!("{tag}: p"));
            assert_approx_eq(wt.ci.0, st.ci.0, 1e-12, 1e-12, &format!("{tag}: ci.0"));
            assert_approx_eq(wt.ci.1, st.ci.1, 1e-12, 1e-12, &format!("{tag}: ci.1"));
            assert_approx_eq(wt.effect_sizes.cohens_d, st.effect_sizes.cohens_d, 1e-12, 1e-12, &format!("{tag}: d"));
        }

        // Two-group ordinary one-way ANOVA satisfies F = t^2 and identical p-value.
        let st = unpaired_t_test(&base, &group_b, true, conf(95.0)).unwrap();
        let aov = ordinary_one_way_anova(&[("A", &base), ("B", &group_b)], conf(95.0)).unwrap();
        assert_approx_eq(aov.f_statistic, st.t_statistic * st.t_statistic, 1e-11, 1e-11, &format!("delta={delta}: F == t^2"));
        assert_approx_eq(aov.p_value, st.p_value, 1e-12, 1e-12, &format!("delta={delta}: ANOVA p == Student p"));
    }
}

#[test]
fn two_group_tukey_matches_student_t_test() {
    let balanced_a = [12.1, 13.4, 11.8, 14.0, 12.9, 13.2];
    let balanced_b = [14.5, 15.8, 13.9, 16.1, 15.0, 14.7];
    let unbalanced_a = [4.2, 5.1, 3.8, 4.9, 5.4];
    let unbalanced_b = [6.0, 7.2, 5.9, 6.8, 7.5, 6.4, 7.1, 6.3];

    for (label, a, b) in [("balanced", &balanced_a[..], &balanced_b[..]), ("unbalanced", &unbalanced_a[..], &unbalanced_b[..])] {
        let st = unpaired_t_test(a, b, true, conf(95.0)).unwrap();
        let sh = col_sheet(&format!("tukey-2g-{label}"), &[("A", a), ("B", b)]);
        let spec = AnalysisSpec::new(
            SheetId::new(format!("res-tukey-{label}")),
            sh.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: curvebook_doc::OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, report_confidence_intervals: true, ..Default::default() },
                ..Default::default()
            }),
        )
        .unwrap();
        let rs = run_analysis(&sh, &spec).unwrap();
        assert_eq!(rs.pairwise_comparisons.len(), 1, "{label}: expected single pairwise contrast");
        let cmp = &rs.pairwise_comparisons[0];
        assert_approx_eq(cmp.estimate_diff.unwrap(), st.mean_a - st.mean_b, 1e-12, 1e-12, &format!("{label}: mean diff"));
        assert_approx_eq(cmp.raw_p_or_q, st.p_value, 1e-8, 1e-8, &format!("{label}: 2-group Tukey p == Student t p"));
    }
}

#[test]
fn student_t_converges_to_standard_normal_as_df_grows() {
    let dfs = [10.0_f64, 50.0, 500.0, 10_000.0, 1e8];
    for &x in &[-2.5_f64, -1.0, 0.0, 1.0, 1.96, 2.5] {
        let target = norm_cdf(x);
        let mut prev_err = f64::INFINITY;
        for &df in &dfs {
            let err = (student_t_cdf(x, df).unwrap() - target).abs();
            if x != 0.0 {
                assert!(err <= prev_err + 1e-15, "x={x}, df={df}: |t_cdf - norm_cdf| failed to decrease ({err} vs {prev_err})");
            }
            prev_err = err;
        }
        assert!(prev_err < 1e-7, "x={x}: df=1e8 t_cdf did not converge to norm_cdf (err={prev_err:.3e})");
    }

    // One-sample Student t p-value converges monotonically to the two-sided normal z-test p-value.
    let z = 1.96_f64;
    let p_norm = 2.0 * norm_sf(z);
    let mut prev_err = f64::INFINITY;
    for &n in &[10.0_f64, 100.0, 10_000.0, 1_000_000.0] {
        let mean = z / n.sqrt();
        let res = one_sample_t_test_from_summary(mean, 1.0, n, 0.0, true, conf(95.0)).unwrap();
        let err = (res.p_value - p_norm).abs();
        assert!(err < prev_err, "n={n}: Student t p-value did not approach normal limit ({err} vs {prev_err})");
        prev_err = err;
    }
    assert!(prev_err < 1e-6, "n=1e6 Student t p-value residual too large: {prev_err:.3e}");
}

#[test]
fn core_tests_shift_scale_permutation_and_group_relabel_invariances() {
    let a = [10.25, 11.5, 9.75, 12.125, 10.625, 11.875, 10.5];
    let b = [12.0, 13.375, 11.875, 13.625, 13.0, 12.875, 13.5];
    let c = [14.125, 15.0, 13.625, 15.5, 14.75, 14.25, 15.875];
    let packed_ab: Vec<f64> = a.iter().chain(b.iter()).copied().collect();
    let packed_abc: Vec<f64> = a.iter().chain(b.iter()).chain(c.iter()).copied().collect();
    let na = a.len();
    let nb = b.len();
    let shifts = [-1_000.0, -7.5, 12.25, 1e5];
    let pos_scales = [1e-4, 0.25, 3.5, 1e4];

    // 1. Shift invariance across two-group parametric/nonparametric and multi-group ANOVA/KW.
    assert_shift_invariant(
        &packed_ab,
        &shifts,
        1e-10,
        1e-10,
        |v| unpaired_t_test(&v[..na], &v[na..], true, conf(95.0)).unwrap().t_statistic,
        "Student t shift",
    );
    assert_shift_invariant(
        &packed_ab,
        &shifts,
        1e-10,
        1e-10,
        |v| welch_t_test(&v[..na], &v[na..], true, conf(95.0)).unwrap().t_statistic,
        "Welch t shift",
    );
    assert_shift_invariant(
        &packed_ab,
        &shifts,
        1e-10,
        1e-10,
        |v| paired_t_test(&v[..na], &v[na..], true, conf(95.0)).unwrap().t_statistic,
        "Paired t shift",
    );
    assert_shift_invariant(
        &packed_ab,
        &shifts,
        1e-12,
        1e-12,
        |v| mann_whitney_u(&v[..na], &v[na..], true, conf(95.0)).unwrap().p_value,
        "Mann-Whitney p shift",
    );
    assert_shift_invariant(
        &packed_ab,
        &shifts,
        1e-12,
        1e-12,
        |v| wilcoxon_matched_pairs(&v[..na], &v[na..], true, conf(95.0), true).unwrap().p_value,
        "Wilcoxon matched-pairs p shift",
    );
    assert_shift_invariant(
        &packed_abc,
        &shifts,
        1e-9,
        1e-9,
        |v| ordinary_one_way_anova(&[("A", &v[..na]), ("B", &v[na..na + nb]), ("C", &v[na + nb..])], conf(95.0)).unwrap().f_statistic,
        "One-way ANOVA F shift",
    );
    assert_shift_invariant(
        &packed_abc,
        &shifts,
        1e-12,
        1e-12,
        |v| kruskal_wallis_test(&[&v[..na], &v[na..na + nb], &v[na + nb..]]).unwrap().h_statistic,
        "Kruskal-Wallis H shift",
    );

    // 2. Positive scale invariance.
    assert_scale_invariant(
        &packed_ab,
        &pos_scales,
        1e-10,
        1e-10,
        |v| unpaired_t_test(&v[..na], &v[na..], true, conf(95.0)).unwrap().t_statistic,
        "Student t scale",
    );
    assert_scale_invariant(
        &packed_ab,
        &pos_scales,
        1e-10,
        1e-10,
        |v| welch_t_test(&v[..na], &v[na..], true, conf(95.0)).unwrap().t_statistic,
        "Welch t scale",
    );
    assert_scale_invariant(
        &packed_ab,
        &pos_scales,
        1e-10,
        1e-10,
        |v| paired_t_test(&v[..na], &v[na..], true, conf(95.0)).unwrap().t_statistic,
        "Paired t scale",
    );
    assert_scale_invariant(
        &packed_ab,
        &pos_scales,
        1e-12,
        1e-12,
        |v| mann_whitney_u(&v[..na], &v[na..], true, conf(95.0)).unwrap().p_value,
        "Mann-Whitney p scale",
    );
    assert_scale_invariant(
        &packed_ab,
        &pos_scales,
        1e-12,
        1e-12,
        |v| wilcoxon_matched_pairs(&v[..na], &v[na..], true, conf(95.0), true).unwrap().p_value,
        "Wilcoxon matched-pairs p scale",
    );
    assert_scale_invariant(
        &packed_abc,
        &pos_scales,
        1e-10,
        1e-10,
        |v| ordinary_one_way_anova(&[("A", &v[..na]), ("B", &v[na..na + nb]), ("C", &v[na + nb..])], conf(95.0)).unwrap().f_statistic,
        "One-way ANOVA F scale",
    );
    assert_scale_invariant(
        &packed_abc,
        &pos_scales,
        1e-12,
        1e-12,
        |v| kruskal_wallis_test(&[&v[..na], &v[na..na + nb], &v[na + nb..]]).unwrap().h_statistic,
        "Kruskal-Wallis H scale",
    );

    // 3. Row-order (permutation) invariance.
    assert_permutation_invariant(
        &a,
        0x2810_1001,
        10,
        1e-12,
        1e-12,
        |v| one_sample_t_test(v, 10.0, true, conf(95.0)).unwrap().t_statistic,
        "1-sample t perm",
    );
    assert_permutation_invariant(
        &a,
        0x2810_1002,
        10,
        1e-12,
        1e-12,
        |v| unpaired_t_test(v, &b, true, conf(95.0)).unwrap().t_statistic,
        "Student t perm",
    );
    assert_permutation_invariant(&a, 0x2810_1003, 10, 1e-12, 1e-12, |v| welch_t_test(v, &b, true, conf(95.0)).unwrap().t_statistic, "Welch t perm");
    assert_permutation_invariant(
        &a,
        0x2810_1004,
        10,
        1e-12,
        1e-12,
        |v| mann_whitney_u(v, &b, true, conf(95.0)).unwrap().p_value,
        "Mann-Whitney perm",
    );

    let pairs: Vec<(f64, f64)> = a.iter().copied().zip(b.iter().copied()).collect();
    assert_permutation_invariant(
        &pairs,
        0x2810_1005,
        10,
        1e-12,
        1e-12,
        |ps| {
            let (xs, ys): (Vec<f64>, Vec<f64>) = ps.iter().copied().unzip();
            paired_t_test(&xs, &ys, true, conf(95.0)).unwrap().t_statistic
        },
        "Paired t pair-order perm",
    );
    assert_permutation_invariant(
        &pairs,
        0x2810_1006,
        10,
        1e-12,
        1e-12,
        |ps| {
            let (xs, ys): (Vec<f64>, Vec<f64>) = ps.iter().copied().unzip();
            wilcoxon_matched_pairs(&xs, &ys, true, conf(95.0), true).unwrap().p_value
        },
        "Wilcoxon matched-pairs pair-order perm",
    );

    // 4. Group-relabelling invariance (swapping A <-> B flips signed estimates & CIs, keeps two-sided p).
    let st_ab = unpaired_t_test(&a, &b, true, conf(95.0)).unwrap();
    let st_ba = unpaired_t_test(&b, &a, true, conf(95.0)).unwrap();
    assert_approx_eq(st_ba.t_statistic, -st_ab.t_statistic, 1e-12, 1e-12, "Student swap t");
    assert_approx_eq(st_ba.p_value, st_ab.p_value, 1e-12, 1e-12, "Student swap p");
    assert_approx_eq(st_ba.ci.0, -st_ab.ci.1, 1e-12, 1e-12, "Student swap ci.0");
    assert_approx_eq(st_ba.ci.1, -st_ab.ci.0, 1e-12, 1e-12, "Student swap ci.1");

    let mw_ab = mann_whitney_u(&a, &b, true, conf(95.0)).unwrap();
    let mw_ba = mann_whitney_u(&b, &a, true, conf(95.0)).unwrap();
    assert_approx_eq(mw_ba.p_value, mw_ab.p_value, 1e-12, 1e-12, "MW swap p");
    assert_approx_eq(mw_ba.hodges_lehmann_diff, -mw_ab.hodges_lehmann_diff, 1e-12, 1e-12, "MW swap HL diff");

    let aov_abc = ordinary_one_way_anova(&[("A", &a), ("B", &b), ("C", &c)], conf(95.0)).unwrap();
    let aov_cab = ordinary_one_way_anova(&[("C", &c), ("A", &a), ("B", &b)], conf(95.0)).unwrap();
    assert_approx_eq(aov_cab.f_statistic, aov_abc.f_statistic, 1e-12, 1e-12, "ANOVA group relabel F");
    assert_approx_eq(aov_cab.p_value, aov_abc.p_value, 1e-12, 1e-12, "ANOVA group relabel p");
}

#[test]
fn bootstrap_translation_invariance() {
    let a = [10.25, 11.5, 9.75, 12.375, 10.875, 11.125, 10.0, 12.625];
    let b = [12.0, 13.875, 11.25, 14.75, 13.5, 13.0, 12.875, 14.125];
    let shifts = [-250.0_f64, 1_000.0];

    for method in [BootstrapCiMethod::Percentile, BootstrapCiMethod::Bca] {
        let spec = BootstrapCiSpec { method, resamples: 200, seed: 2810 };

        let base_unp = bootstrap_two_group_unpaired(&a, &b, conf(95.0), spec).unwrap();
        let base_pair = bootstrap_two_group_paired(&a, &b, conf(95.0), spec).unwrap();
        let base_med = bootstrap_one_sample_median(&a, conf(95.0), spec).unwrap();

        for &shift in &shifts {
            let sa: Vec<f64> = a.iter().map(|&x| x + shift).collect();
            let sb: Vec<f64> = b.iter().map(|&x| x + shift).collect();

            // Unpaired two-group bootstrap contrasts are translation-invariant under (A + c, B + c).
            let sh_unp = bootstrap_two_group_unpaired(&sa, &sb, conf(95.0), spec).unwrap();
            for (name, r0, r1) in [
                ("unpaired mean_diff", base_unp.mean_difference.as_ref().unwrap(), sh_unp.mean_difference.as_ref().unwrap()),
                ("unpaired median_diff", base_unp.median_difference.as_ref().unwrap(), sh_unp.median_difference.as_ref().unwrap()),
                ("unpaired hedges_g", base_unp.hedges_g.as_ref().unwrap(), sh_unp.hedges_g.as_ref().unwrap()),
                (
                    "unpaired cliffs_delta",
                    base_unp.cliffs_delta.as_ref().unwrap().as_ref().unwrap(),
                    sh_unp.cliffs_delta.as_ref().unwrap().as_ref().unwrap(),
                ),
            ] {
                let tag = format!("{method:?} {name} shift={shift}");
                assert_approx_eq(r1.estimate, r0.estimate, 1e-10, 1e-10, &format!("{tag} estimate"));
                assert_approx_eq(r1.lower, r0.lower, 1e-10, 1e-10, &format!("{tag} lower"));
                assert_approx_eq(r1.upper, r0.upper, 1e-10, 1e-10, &format!("{tag} upper"));
                assert_approx_eq(r1.bootstrap_se, r0.bootstrap_se, 1e-10, 1e-10, &format!("{tag} se"));
            }

            // Paired two-group bootstrap contrasts are translation-invariant under (A + c, B + c).
            let sh_pair = bootstrap_two_group_paired(&sa, &sb, conf(95.0), spec).unwrap();
            for (name, r0, r1) in [
                ("paired mean_diff", base_pair.mean_difference.as_ref().unwrap(), sh_pair.mean_difference.as_ref().unwrap()),
                ("paired median_diff", base_pair.median_difference.as_ref().unwrap(), sh_pair.median_difference.as_ref().unwrap()),
                ("paired hedges_gz", base_pair.hedges_g.as_ref().unwrap(), sh_pair.hedges_g.as_ref().unwrap()),
            ] {
                let tag = format!("{method:?} {name} shift={shift}");
                assert_approx_eq(r1.estimate, r0.estimate, 1e-10, 1e-10, &format!("{tag} estimate"));
                assert_approx_eq(r1.lower, r0.lower, 1e-10, 1e-10, &format!("{tag} lower"));
                assert_approx_eq(r1.upper, r0.upper, 1e-10, 1e-10, &format!("{tag} upper"));
                assert_approx_eq(r1.bootstrap_se, r0.bootstrap_se, 1e-10, 1e-10, &format!("{tag} se"));
            }

            // One-sample median bootstrap is translation-equivariant: CI shifts by +c, SE is invariant.
            let sh_med = bootstrap_one_sample_median(&sa, conf(95.0), spec).unwrap();
            let tag = format!("{method:?} one_sample_median shift={shift}");
            assert_approx_eq(sh_med.estimate, base_med.estimate + shift, 1e-10, 1e-10, &format!("{tag} estimate"));
            assert_approx_eq(sh_med.lower, base_med.lower + shift, 1e-10, 1e-10, &format!("{tag} lower"));
            assert_approx_eq(sh_med.upper, base_med.upper + shift, 1e-10, 1e-10, &format!("{tag} upper"));
            assert_approx_eq(sh_med.bootstrap_se, base_med.bootstrap_se, 1e-10, 1e-10, &format!("{tag} se"));
        }
    }
}
