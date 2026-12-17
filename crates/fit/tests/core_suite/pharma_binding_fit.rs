use curvebook_fit::{FitStatus, get_builtin_model};
use curvebook_testkit::assert_approx_eq;

use crate::common::{cfg_rules, dataset_param_val, fit_with, rule_const, rule_per_ds, rule_shared_bounds, series_eval};

#[test]
fn two_site_total_and_ns_global_fit_recovery() {
    let model = get_builtin_model("two_site_total_and_ns_global").unwrap();
    let true_p = [120.0, 0.45, 240.0, 22.0, 0.75, 14.0];

    let xs = [0.05, 0.15, 0.4, 1.0, 2.5, 6.0, 15.0, 35.0, 80.0, 160.0];
    let datasets = [series_eval(model.as_ref(), 0, "Total", &xs, &true_p), series_eval(model.as_ref(), 1, "Nonspecific", &xs, &true_p)];

    let cfg_def = cfg_rules(vec![
        rule_shared_bounds("BmaxHi", None, Some(0.0), None),
        rule_shared_bounds("KdHi", None, Some(1e-12), None),
        rule_shared_bounds("BmaxLo", None, Some(0.0), None),
        rule_shared_bounds("KdLo", None, Some(1e-12), None),
        rule_shared_bounds("NS", None, Some(0.0), None),
        rule_shared_bounds("Background", None, None, None),
    ]);
    let res_def = fit_with(model.as_ref(), &datasets, &cfg_def);
    assert_eq!(res_def.status, FitStatus::Converged);

    let (mut b_hi, mut k_hi, mut b_lo, mut k_lo) = (
        dataset_param_val(&res_def, 0, "BmaxHi"),
        dataset_param_val(&res_def, 0, "KdHi"),
        dataset_param_val(&res_def, 0, "BmaxLo"),
        dataset_param_val(&res_def, 0, "KdLo"),
    );
    if k_hi > k_lo {
        std::mem::swap(&mut b_hi, &mut b_lo);
        std::mem::swap(&mut k_hi, &mut k_lo);
    }
    assert_approx_eq(b_hi, true_p[0], 1e-4, 1e-4, "def BmaxHi");
    assert_approx_eq(k_hi, true_p[1], 1e-4, 1e-4, "def KdHi");
    assert_approx_eq(b_lo, true_p[2], 1e-4, 1e-4, "def BmaxLo");
    assert_approx_eq(k_lo, true_p[3], 1e-4, 1e-4, "def KdLo");
    for ds in [0, 1] {
        assert_approx_eq(dataset_param_val(&res_def, ds, "NS"), true_p[4], 1e-6, 1e-6, "def NS");
        assert_approx_eq(dataset_param_val(&res_def, ds, "Background"), true_p[5], 1e-5, 1e-5, "def Background");
    }

    let cfg_ovr = cfg_rules(vec![
        rule_shared_bounds("BmaxHi", Some(80.0), Some(0.0), None),
        rule_shared_bounds("KdHi", Some(0.2), Some(1e-12), None),
        rule_shared_bounds("BmaxLo", Some(180.0), Some(0.0), None),
        rule_shared_bounds("KdLo", Some(10.0), Some(1e-12), None),
        rule_shared_bounds("NS", Some(0.3), Some(0.0), None),
        rule_shared_bounds("Background", Some(5.0), None, None),
    ]);
    let res_ovr = fit_with(model.as_ref(), &datasets, &cfg_ovr);
    assert_eq!(res_ovr.status, FitStatus::Converged);
    for (name, exp) in [("BmaxHi", true_p[0]), ("KdHi", true_p[1]), ("BmaxLo", true_p[2]), ("KdLo", true_p[3])] {
        assert_approx_eq(dataset_param_val(&res_ovr, 0, name), exp, 1e-5, 1e-5, name);
    }
}

#[test]
fn one_site_competition_ligand_depletion_fit_recovery() {
    let model = get_builtin_model("one_site_competition_ligand_depletion").unwrap();
    let true_fit = [12.0, 2.5, 1.2, -8.25, 0.1];
    let xs: Vec<f64> = (-22..=-8).map(|k| k as f64 * 0.5).collect();
    let ds0 = series_eval(model.as_ref(), 0, "CompetitionDepleted", &xs, &true_fit);
    let res_def = fit_with(
        model.as_ref(),
        std::slice::from_ref(&ds0),
        &cfg_rules(vec![rule_const("HotNM", true_fit[1]), rule_const("KdNM", true_fit[2]), rule_const("NS", true_fit[4])]),
    );
    assert_eq!(res_def.status, FitStatus::Converged);
    assert_approx_eq(dataset_param_val(&res_def, 0, "Rt"), true_fit[0], 1e-5, 1e-5, "def Rt");
    assert_approx_eq(dataset_param_val(&res_def, 0, "LogKi"), true_fit[3], 1e-5, 1e-5, "def LogKi");

    let ds1 = series_eval(model.as_ref(), 1, "HighHot", &xs, &[12.0, 8.0, 1.2, -8.25, 0.1]);
    let cfg_g = cfg_rules(vec![
        rule_shared_bounds("Rt", Some(8.0), Some(0.0), None),
        rule_per_ds("HotNM", &[(0, 2.5), (1, 8.0)]),
        rule_shared_bounds("KdNM", Some(2.0), Some(1e-9), None),
        rule_shared_bounds("LogKi", Some(-7.5), None, None),
        rule_const("NS", 0.1),
    ]);
    let res_g = fit_with(model.as_ref(), &[ds0, ds1], &cfg_g);
    assert_eq!(res_g.status, FitStatus::Converged);
    assert_approx_eq(dataset_param_val(&res_g, 0, "Rt"), true_fit[0], 1e-5, 1e-5, "global Rt");
    assert_approx_eq(dataset_param_val(&res_g, 0, "KdNM"), true_fit[2], 1e-5, 1e-5, "global KdNM");
    assert_approx_eq(dataset_param_val(&res_g, 0, "LogKi"), true_fit[3], 1e-5, 1e-5, "global LogKi");
}
