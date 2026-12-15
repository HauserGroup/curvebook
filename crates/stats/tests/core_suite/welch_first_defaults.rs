//! Welch-first default and single-omnibus `WelchAnova` / `LognormalWelch` tests (`R33.10`, `SP4.2`).

use curvebook_doc::{AnalysisKind, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, TwoGroupMethod, TwoGroupSpec};
use curvebook_stats::anova::unequal_variance_one_way_anova;

use crate::common::{assert_close, col_sheet, group_input_slice, run_kind, scalar, tab_by_id};

#[test]
fn unpaired_defaults_select_welch_t_and_welch_anova() {
    assert_eq!(TwoGroupSpec::default().method, TwoGroupMethod::WelchT);
    assert_eq!(OneWayAnovaSpec::default().method, OneWayMethod::WelchAnova);
}

#[test]
fn welch_anova_emits_single_primary_omnibus_p_without_competing_brown_forsythe() {
    let g1 = [10.0, 12.0, 11.0, 13.0, 9.0];
    let g2 = [20.0, 28.0, 16.0, 32.0, 24.0];
    let g3 = [35.0, 36.0, 34.5, 35.5, 36.5];
    let sh = col_sheet("welch-single", &[("G1", &g1), ("G2", &g2), ("G3", &g3)]);

    let res = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::WelchAnova,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();

    // Single primary omnibus table with exactly one Welch row (no competing Brown-Forsythe omnibus row).
    let tab = tab_by_id(&res, "welch-anova");
    assert_eq!(tab.row_labels, vec!["Welch's ANOVA"]);
    assert!(res.lookup_scalar("Brown-Forsythe F*", None).is_none());
    assert!(res.lookup_scalar("Brown-Forsythe P value", None).is_none());

    // Matches direct unequal_variance_one_way_anova Welch W / P oracle.
    let inputs = [group_input_slice(0, "G1", &g1), group_input_slice(1, "G2", &g2), group_input_slice(2, "G3", &g3)];
    let uv = unequal_variance_one_way_anova(&inputs).unwrap();
    assert_close(scalar(&res, "Welch W"), uv.welch_w, 1e-12, "Welch W");
    assert_close(scalar(&res, "Welch P value"), uv.welch_p, 1e-12, "Welch P");
    assert_close(scalar(&res, "P value"), uv.welch_p, 1e-12, "Primary P matches Welch P");
    assert!(tab_by_id(&res, "effect-sizes").rows.len() == 3);
}

#[test]
fn lognormal_welch_emits_single_omnibus_p_and_geometric_means() {
    let g1 = [1.5, 2.0, 2.5, 3.0, 2.2];
    let g2 = [8.0, 12.0, 15.0, 9.5, 11.0];
    let g3 = [30.0, 45.0, 25.0, 50.0, 38.0];
    let sh = col_sheet("ln-welch", &[("G1", &g1), ("G2", &g2), ("G3", &g3)]);

    let res = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::LognormalWelch,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();

    let tab = tab_by_id(&res, "welch-anova");
    assert_eq!(tab.title, "Lognormal Welch's ANOVA");
    assert_eq!(tab.row_labels, vec!["Welch's ANOVA"]);
    assert!(res.lookup_scalar("Brown-Forsythe P value", None).is_none());

    let ln1: Vec<f64> = g1.iter().map(|v| v.ln()).collect();
    let ln2: Vec<f64> = g2.iter().map(|v| v.ln()).collect();
    let ln3: Vec<f64> = g3.iter().map(|v| v.ln()).collect();
    let inputs = [group_input_slice(0, "G1", &ln1), group_input_slice(1, "G2", &ln2), group_input_slice(2, "G3", &ln3)];
    let uv = unequal_variance_one_way_anova(&inputs).unwrap();
    assert_close(scalar(&res, "Welch W"), uv.welch_w, 1e-12, "Lognormal Welch W");
    assert_close(scalar(&res, "Welch P value"), uv.welch_p, 1e-12, "Lognormal Welch P");
    assert_eq!(tab_by_id(&res, "group-geometric-means").rows.len(), 3);
}
