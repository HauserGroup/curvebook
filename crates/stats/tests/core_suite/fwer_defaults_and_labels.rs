#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Earned tests for R33.11: family-wise follow-up defaults (`SP8.4`, `SPD15`)
//! and interval/family labels (`SP8.6`, `SPD17`).

use curvebook_doc::{
    AnalysisKind, IntervalCoverage, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, PValueStackSpec,
};
use curvebook_stats::anova::run_one_way_anova;

use crate::common::{col_sheet, run_kind, tab_by_id};

#[test]
fn sp8_4_follow_up_defaults_by_variance_model_and_question() {
    // Default OneWayAnovaSpec pairs Welch's ANOVA with Games-Howell all-pairs FWER control.
    let def = OneWayAnovaSpec::default();
    assert_eq!(def.method, OneWayMethod::WelchAnova);
    assert_eq!(def.multiplicity.method, MultiplicityMethod::GamesHowell);
    assert_eq!(def.multiplicity.control_column, None);

    // Welch family: Games-Howell all-pairs, Holm-adjusted Welch vs. control.
    for method in [OneWayMethod::WelchAnova, OneWayMethod::LognormalWelch, OneWayMethod::BrownForsytheAndWelch, OneWayMethod::LognormalWelchBf] {
        assert!(method.uses_welch_unequal_variances());
        assert_eq!(method.default_all_pairs_multiplicity(), MultiplicityMethod::GamesHowell);
        let vs_ctrl = method.default_vs_control_multiplicity(1);
        assert_eq!(vs_ctrl.method, MultiplicityMethod::HolmBonferroni);
        assert_eq!(vs_ctrl.control_column, Some(1));
    }

    // Equal-variance family: Tukey-Kramer all-pairs, Dunnett vs. control.
    for method in [OneWayMethod::OrdinaryAnova, OneWayMethod::LognormalOrdinary] {
        assert!(!method.uses_welch_unequal_variances());
        assert_eq!(method.default_all_pairs_multiplicity(), MultiplicityMethod::TukeyHsd);
        let vs_ctrl = method.default_vs_control_multiplicity(0);
        assert_eq!(vs_ctrl.method, MultiplicityMethod::Dunnett { control_column: 0 });
        assert_eq!(vs_ctrl.control_column, None);
    }

    // Screening / P-value stacks retain FDR defaults.
    let mr = MultipleRowTestsSpec::default();
    assert_eq!(mr.multiplicity.method, MultiplicityMethod::BenjaminiHochbergFdr);
    assert!(mr.multiplicity.method.is_fdr());
    assert!(PValueStackSpec::default().method.is_fdr());
}

#[test]
fn sp8_6_simultaneous_marginal_fdr_and_unadjusted_labels_and_full_reporting() {
    // Four groups: A & B nearly identical (non-significant), C & D shifted (significant).
    let sheet = col_sheet(
        "sp86-col",
        &[
            ("Ctrl", &[10.0, 10.2, 9.8, 10.1, 9.9]),
            ("Low", &[10.1, 10.3, 9.9, 10.0, 10.2]),
            ("Mid", &[14.0, 14.5, 13.8, 14.2, 14.1]),
            ("High", &[20.0, 22.0, 18.5, 21.5, 19.0]),
        ],
    );

    // 1. Default Welch + Games-Howell: simultaneous CIs, Adjusted P, all m = 6 pairs reported.
    let gh = run_kind(&sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    let gh_tab = tab_by_id(&gh, "multiple-comparisons");
    assert_eq!(gh_tab.rows.len(), 6, "all 6 comparisons including non-significant ones must be reported");
    assert!(gh_tab.column_headers.iter().any(|h| h == "Adjusted P"), "headers={:?}", gh_tab.column_headers);
    assert!(gh_tab.column_headers.iter().any(|h| h == "95% Simultaneous CI of Diff."), "headers={:?}", gh_tab.column_headers);
    let gh_notes = gh_tab.footnotes.join(" ");
    assert!(gh_notes.contains("all pairwise comparisons (m = 6); all 6 comparisons reported"), "notes={gh_notes}");
    assert!(gh_notes.contains("Games-Howell") && gh_notes.contains("FWER"), "notes={gh_notes}");
    assert!(gh_notes.contains("Intervals are simultaneous (family-wide 95% coverage)"), "notes={gh_notes}");

    // 2. Welch + Holm vs. control: Adjusted P, treatment vs. control (m = 3), omitted simultaneous CIs note.
    let holm_spec = OneWayAnovaSpec {
        method: OneWayMethod::WelchAnova,
        multiplicity: OneWayMethod::WelchAnova.default_vs_control_multiplicity(0),
        ..OneWayAnovaSpec::default()
    };
    let holm = run_kind(&sheet, AnalysisKind::OneWayAnova(holm_spec)).unwrap();
    let holm_tab = tab_by_id(&holm, "multiple-comparisons");
    assert_eq!(holm_tab.rows.len(), 3);
    assert!(holm_tab.column_headers.iter().any(|h| h == "Adjusted P"));
    let holm_notes = holm_tab.footnotes.join(" ");
    assert!(holm_notes.contains("treatment vs. control (m = 3)"), "notes={holm_notes}");
    assert!(holm_notes.contains("Holm-Bonferroni") && holm_notes.contains("FWER"), "notes={holm_notes}");
    assert!(holm_notes.contains("adjusting P values alone does not adjust confidence intervals"), "notes={holm_notes}");

    // 3. Unadjusted Fisher's LSD: Unadjusted P, Marginal CI, and expected false positives m * alpha = 0.30.
    let lsd_spec = OneWayAnovaSpec {
        method: OneWayMethod::OrdinaryAnova,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
    };
    let lsd = run_kind(&sheet, AnalysisKind::OneWayAnova(lsd_spec)).unwrap();
    let lsd_tab = tab_by_id(&lsd, "multiple-comparisons");
    assert_eq!(lsd_tab.rows.len(), 6);
    assert!(lsd_tab.column_headers.iter().any(|h| h == "Unadjusted P"), "headers={:?}", lsd_tab.column_headers);
    assert!(lsd_tab.column_headers.iter().any(|h| h == "95% Marginal CI of Diff."), "headers={:?}", lsd_tab.column_headers);
    let lsd_notes = lsd_tab.footnotes.join(" ");
    assert!(lsd_notes.contains("Intervals are marginal (single-contrast 95% coverage"), "notes={lsd_notes}");
    assert!(lsd_notes.contains("Expected false positives under the universal null: m * alpha = 6 * 0.0500 = 0.30"), "notes={lsd_notes}");

    // 4. FDR (Benjamini-Hochberg): column header explicitly labelled "FDR q value".
    let fdr_spec = OneWayAnovaSpec { method: OneWayMethod::WelchAnova, multiplicity: MultiplicitySpec::fdr_default(), ..OneWayAnovaSpec::default() };
    let fdr = run_kind(&sheet, AnalysisKind::OneWayAnova(fdr_spec)).unwrap();
    let fdr_tab = tab_by_id(&fdr, "multiple-comparisons");
    assert!(fdr_tab.column_headers.iter().any(|h| h == "FDR q value"), "headers={:?}", fdr_tab.column_headers);
    let fdr_notes = fdr_tab.footnotes.join(" ");
    assert!(fdr_notes.contains("FDR q values reported"), "notes={fdr_notes}");

    // 5. Lognormal Welch + Games-Howell preserves "Simultaneous" on back-transformed ratio CIs.
    let ln_spec = OneWayAnovaSpec::for_method(OneWayMethod::LognormalWelch);
    let ln_analysis = curvebook_doc::AnalysisSpec::new("res-ln", "sp86-col", AnalysisKind::OneWayAnova(ln_spec.clone())).unwrap();
    let ln_res = run_one_way_anova(&sheet, &ln_analysis, &ln_spec).unwrap();
    let ln_tab = tab_by_id(&ln_res, "multiple-comparisons");
    assert!(ln_tab.column_headers.iter().any(|h| h == "95% Simultaneous CI of Log Diff."), "headers={:?}", ln_tab.column_headers);
    assert!(ln_tab.column_headers.iter().any(|h| h == "95% Simultaneous CI of Ratio"), "headers={:?}", ln_tab.column_headers);

    // IntervalCoverage classification sanity.
    assert_eq!(MultiplicityMethod::GamesHowell.interval_coverage(), IntervalCoverage::Simultaneous);
    assert_eq!(MultiplicityMethod::TukeyHsd.interval_coverage(), IntervalCoverage::Simultaneous);
    assert_eq!(MultiplicityMethod::FisherLsd.interval_coverage(), IntervalCoverage::Marginal);
    assert_eq!(MultiplicityMethod::HolmBonferroni.interval_coverage(), IntervalCoverage::Omitted);
}
