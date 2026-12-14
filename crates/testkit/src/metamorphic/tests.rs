use super::{
    APPLICABILITY_TABLE, RelationKind, ScalarCheck, ScalarExpectation, XfailEntry, XfailLedger, XfailOutcome, build_column_sheet,
    check_failed_error_classification, check_methods_report_honesty, check_result_sheet_coherence, check_scalar_relation, lookup_applicability,
    raw_replicates_to_mean_sd_n, stress_scale_y_factors, transform_insert_empty_interior_ar1_timepoint, transform_insert_empty_rows,
    transform_permute_rows, transform_scale_y, transform_shift_y, transform_swap_groups, verify_applicability_table_exhaustiveness,
};
use curvebook_doc::{
    AnalysisKind, AnalysisKindId, AnalysisSpec, ColumnDesignHint, ErrorCode, ResultCell, ResultProvenance, ResultScalarEntry, ResultSheet,
    ResultStatus, ResultTab, ResultTabKind, RuntimePValueMethod, SheetId, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};

#[test]
fn applicability_table_is_exhaustive_across_all_kinds_and_core_enums() {
    assert_eq!(verify_applicability_table_exhaustiveness(), Ok(()));
    assert!(APPLICABILITY_TABLE.len() >= AnalysisKindId::COUNT);
    let poly2 = lookup_applicability(AnalysisKindId::NonlinearRegression, "polynomial_2");
    let poly3 = lookup_applicability(AnalysisKindId::NonlinearRegression, "polynomial_3");
    assert!(poly2.is_some_and(|r| r.applicability_of(RelationKind::ShiftX).is_applicable()));
    assert!(poly3.is_some_and(|r| r.applicability_of(RelationKind::ShiftX).is_applicable()));
    let ar1 = lookup_applicability(AnalysisKindId::OneWayAnova, "repeated_measures_ar1");
    assert!(ar1.is_some_and(|r| r.applicability_of(RelationKind::EmptyInteriorAr1Timepoint).is_applicable()));
}

#[test]
fn stress_scale_y_factors_include_2_pow_900_and_1e_neg_200() {
    let [hi, lo] = stress_scale_y_factors();
    assert!(hi.is_finite() && hi > 1.0e270);
    assert!(lo.is_finite() && lo > 0.0 && lo <= 1.0e-200);
}

#[test]
fn strict_xfail_ledger_detects_unexpected_pass_and_unexpected_failure() {
    static ENTRIES: &[XfailEntry] = &[XfailEntry { id: "CB-999", case_key: "known_bug", reason: "demo" }];
    let ledger = XfailLedger::new(ENTRIES);
    assert_eq!(ledger.evaluate("clean_case", Ok(())), XfailOutcome::Passed);
    assert!(matches!(ledger.evaluate("known_bug", Err("still broken".to_owned())), XfailOutcome::ExpectedFailure { id: "CB-999", .. }));
    assert_eq!(ledger.evaluate("known_bug", Ok(())), XfailOutcome::UnexpectedPass { id: "CB-999" });
    assert!(matches!(ledger.evaluate("new_bug", Err("boom".to_owned())), XfailOutcome::UnexpectedFailure { .. }));
}

#[test]
fn datasheet_transforms_preserve_structure_and_convert_mean_sd_n() {
    let sheet = build_column_sheet("c1", "Col", ColumnDesignHint::PairedRepeatedMeasures, &[("T0", &[1.0, 2.0, 3.0]), ("T1", &[4.0, 5.0, 6.0])]);
    let sheet = match sheet {
        Ok(s) => s,
        Err(e) => panic!("build_column_sheet failed: {e}"),
    };
    let shifted = transform_shift_y(&sheet, 10.0, &[]);
    let scaled = transform_scale_y(&sheet, 2.0, &[]);
    let permuted = transform_permute_rows(&sheet, 42);
    let swapped = transform_swap_groups(&sheet, 0, 1);
    let with_empty = transform_insert_empty_rows(&sheet, &[1]);
    let with_ar1_gap = transform_insert_empty_interior_ar1_timepoint(&sheet, 1, "Gap");
    let summary = raw_replicates_to_mean_sd_n(&sheet);

    assert_eq!(shifted.archetype.row_count(), 3);
    assert_eq!(scaled.archetype.row_count(), 3);
    assert_eq!(permuted.archetype.row_count(), 3);
    assert_eq!(swapped.archetype.column_count(), 2);
    assert_eq!(with_empty.archetype.row_count(), 4);
    assert!(with_ar1_gap.is_ok_and(|s| s.archetype.column_count() == 3));
    assert!(summary.is_ok_and(|s| matches!(s.archetype, TableArchetype::Column(_))));
}

#[test]
fn coherence_pass_catches_aic_mismatch_zero_exact_p_corr_diag_and_methods_dishonesty() {
    let spec = AnalysisSpec::new(
        SheetId::new("r1"),
        SheetId::new("d1"),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..TwoGroupSpec::default() }),
    )
    .unwrap_or_else(|e| panic!("AnalysisSpec::new: {e}"));
    let mut sheet = ResultSheet::new(spec).unwrap_or_else(|e| panic!("ResultSheet::new: {e}"));
    sheet.status = ResultStatus::UpToDate;
    sheet.p_value_method = Some(RuntimePValueMethod::ExactConditionalPermutation);
    sheet.scalars.push(ResultScalarEntry { key: "PValue".to_owned(), data_set_index: None, value: 0.0, units: None });
    sheet.scalars.push(ResultScalarEntry { key: "REML log-likelihood (full)".to_owned(), data_set_index: None, value: -10.0, units: None });
    sheet.scalars.push(ResultScalarEntry { key: "REML AIC".to_owned(), data_set_index: None, value: 23.3, units: None });
    sheet.tabs.push(ResultTab {
        id: "corr-matrix-p".to_owned(),
        title: "P".to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["A".to_owned()],
        row_labels: vec!["A".to_owned()],
        rows: vec![vec![ResultCell::PValue { raw: 0.0, formatted: "<0.0001".to_owned(), stars: "****".to_owned() }]],
        footnotes: Vec::new(),
    });

    let violations = check_result_sheet_coherence(&sheet);
    let codes: Vec<&str> = violations.iter().map(|v| v.code).collect();
    assert!(codes.contains(&"aic_bic_ll_mismatch"), "expected aic_bic_ll_mismatch in {codes:?}");
    assert!(codes.contains(&"finite_sample_zero_p"), "expected finite_sample_zero_p in {codes:?}");
    assert!(codes.contains(&"corr_diagonal_sanity"), "expected corr_diagonal_sanity in {codes:?}");

    // Methods report honesty + error classification checks
    sheet.status = ResultStatus::Failed { code: ErrorCode::InsufficientData, message: "too few rows".to_owned() };
    assert!(check_failed_error_classification(&sheet, ErrorCode::InsufficientData).is_ok());
    assert!(check_failed_error_classification(&sheet, ErrorCode::BadInput).is_err());
    let dishonest = check_methods_report_honesty(&sheet, "An unpaired t-test was performed.");
    assert!(!dishonest.is_empty());
    let honest = check_methods_report_honesty(&sheet, "The unpaired t-test failed due to insufficient data.");
    assert!(honest.is_empty());

    sheet.status = ResultStatus::Imported;
    sheet.provenance =
        ResultProvenance::Imported { source_format: "pzfx".to_owned(), original_kind_label: "t test".to_owned(), reason: "snapshot".to_owned() };
    assert!(!check_methods_report_honesty(&sheet, "Analysis was performed in CurveBook.").is_empty());
    assert!(check_methods_report_honesty(&sheet, "Imported snapshot preserved from .pzfx file.").is_empty());
}

#[test]
fn scalar_relation_checker_validates_invariant_and_equivariant_relations() {
    let make_sheet = |id: &str, val: f64| {
        let spec = AnalysisSpec::new(SheetId::new(id), SheetId::new("d1"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))
            .unwrap_or_else(|e| panic!("AnalysisSpec::new: {e}"));
        let mut s = ResultSheet::new(spec).unwrap_or_else(|e| panic!("ResultSheet::new: {e}"));
        s.status = ResultStatus::UpToDate;
        s.scalars.push(ResultScalarEntry { key: "t".to_owned(), data_set_index: None, value: val, units: None });
        s
    };
    let a = make_sheet("a", 2.5);
    let b = make_sheet("b", 2.5);
    let c = make_sheet("c", -2.5);
    let d = make_sheet("d", 12.5);

    assert!(check_scalar_relation(&a, &b, &ScalarCheck::invariant("t", None, 1e-12, 1e-12), "inv").is_ok());
    assert!(
        check_scalar_relation(
            &a,
            &c,
            &ScalarCheck { key: "t", data_set_index: None, expectation: ScalarExpectation::Negated, abs_tol: 1e-12, rel_tol: 1e-12 },
            "neg"
        )
        .is_ok()
    );
    assert!(
        check_scalar_relation(
            &a,
            &d,
            &ScalarCheck { key: "t", data_set_index: None, expectation: ScalarExpectation::ShiftedBy(10.0), abs_tol: 1e-12, rel_tol: 1e-12 },
            "shift"
        )
        .is_ok()
    );
}

#[test]
fn one_sample_ratio_t_coherence_uses_hypothetical_not_one() {
    let make_ratio_sheet = |lo: f64, hi: f64, p_val: f64| {
        let spec = AnalysisSpec::new(
            SheetId::new("r_ratio"),
            SheetId::new("d1"),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::OneSampleRatioT { hypothetical: 10.0 },
                ..TwoGroupSpec::default()
            }),
        )
        .unwrap_or_else(|e| panic!("AnalysisSpec::new: {e}"));
        let mut sheet = ResultSheet::new(spec).unwrap_or_else(|e| panic!("ResultSheet::new: {e}"));
        sheet.status = ResultStatus::UpToDate;
        sheet.scalars.push(ResultScalarEntry { key: "PValue".to_owned(), data_set_index: None, value: p_val, units: None });
        sheet.tabs.push(ResultTab {
            id: "main".to_owned(),
            title: "Main".to_owned(),
            kind: ResultTabKind::MainSummary,
            column_headers: vec!["Value".to_owned()],
            row_labels: vec!["CI of geometric mean".to_owned()],
            rows: vec![vec![ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) }]],
            footnotes: Vec::new(),
        });
        sheet
    };

    // CI [8.0, 12.0] contains hypothetical=10.0 (even though it excludes 1.0) and p=0.50 does not reject -> coherent.
    let coherent = make_ratio_sheet(8.0, 12.0, 0.50);
    let coherent_violations = check_result_sheet_coherence(&coherent);
    assert!(!coherent_violations.iter().any(|v| v.code == "ci_pvalue_disagreement"), "unexpected ci_pvalue_disagreement: {coherent_violations:?}");

    // CI [0.5, 2.0] contains 1.0 but excludes hypothetical=10.0 while p=0.50 does not reject -> must flag disagreement.
    let incoherent = make_ratio_sheet(0.5, 2.0, 0.50);
    let incoherent_violations = check_result_sheet_coherence(&incoherent);
    assert!(incoherent_violations.iter().any(|v| v.code == "ci_pvalue_disagreement"), "expected ci_pvalue_disagreement in {incoherent_violations:?}");
}

fn up_to_date_sheet(id: &str) -> ResultSheet {
    let spec = AnalysisSpec::new(SheetId::new(id), SheetId::new("d1"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))
        .unwrap_or_else(|e| panic!("AnalysisSpec::new: {e}"));
    let mut s = ResultSheet::new(spec).unwrap_or_else(|e| panic!("ResultSheet::new: {e}"));
    s.status = ResultStatus::UpToDate;
    s
}

fn one_tab(id: &str, rows: Vec<Vec<ResultCell>>) -> ResultTab {
    let n = rows.len();
    ResultTab {
        id: id.to_owned(),
        title: id.to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: (0..n).map(|i| format!("C{i}")).collect(),
        row_labels: (0..n).map(|i| format!("R{i}")).collect(),
        rows,
        footnotes: Vec::new(),
    }
}

/// `CB-1105`: for `ScaledBy(factor)` the absolute tolerance scales with `|factor|`, so at the 1e-200 stress
/// scale a zero (or wrong-sign) result no longer passes against a nonzero baseline.
#[test]
fn scaled_by_relation_scales_absolute_tolerance_with_the_factor() {
    let with_t = |id: &str, val: f64| {
        let mut s = up_to_date_sheet(id);
        s.scalars.push(ResultScalarEntry { key: "t".to_owned(), data_set_index: None, value: val, units: None });
        s
    };
    let check = ScalarCheck { key: "t", data_set_index: None, expectation: ScalarExpectation::ScaledBy(1e-200), abs_tol: 1e-7, rel_tol: 1e-6 };
    let base = with_t("base", 2.0);
    assert!(check_scalar_relation(&base, &with_t("ok", 2.0e-200), &check, "exact").is_ok());
    assert!(check_scalar_relation(&base, &with_t("zero", 0.0), &check, "zero").is_err());
    assert!(check_scalar_relation(&base, &with_t("sign", -2.0e-200), &check, "sign").is_err());
    // A large factor still accepts a result within the relative tolerance.
    let big = ScalarCheck { expectation: ScalarExpectation::ScaledBy(2f64.powi(900)), ..check };
    assert!(check_scalar_relation(&base, &with_t("big", 2.0 * 2f64.powi(900) * (1.0 + 1e-9)), &big, "big").is_ok());
}

/// `CB-1106`: an inverted CI is caught at any magnitude (the slack is relative, not an absolute 1e-12).
#[test]
fn coherence_flags_inverted_ci_at_tiny_magnitude() {
    let ci =
        |lo: f64, hi: f64| ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) };
    let codes = |cell: ResultCell| {
        let mut sheet = up_to_date_sheet("ci");
        sheet.tabs.push(one_tab("summary", vec![vec![cell]]));
        check_result_sheet_coherence(&sheet).iter().map(|v| v.code).collect::<Vec<_>>()
    };
    assert!(codes(ci(2e-200, 1e-200)).contains(&"ci_inverted"));
    assert!(!codes(ci(1e-200, 2e-200)).contains(&"ci_inverted"));
    assert!(!codes(ci(1.0, 1.0)).contains(&"ci_inverted"));
    // Round-off at the 1e-12 relative level is still tolerated.
    assert!(!codes(ci(1.0 + 1e-13, 1.0)).contains(&"ci_inverted"));
}

/// `CB-1107`: a ragged `corr-matrix-r` (a short row after row 0) is reported as `corr_matrix_not_square`
/// instead of panicking with an out-of-bounds index.
#[test]
fn coherence_reports_ragged_correlation_matrix_without_panicking() {
    let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
    let mut sheet = up_to_date_sheet("corr");
    sheet.tabs.push(one_tab("corr-matrix-r", vec![vec![num(1.0), num(0.5), num(0.2)], Vec::new(), vec![num(0.2), num(0.1), num(1.0)]]));
    let codes: Vec<&str> = check_result_sheet_coherence(&sheet).iter().map(|v| v.code).collect();
    assert_eq!(codes.iter().filter(|c| **c == "corr_matrix_not_square").count(), 1, "{codes:?}");
}

/// `CB-1108`: a ledger entry whose case is never evaluated (renamed or retired) is an error, as is a
/// duplicated `case_key`; entries outside the suite's prefix are ignored.
#[test]
fn strict_xfail_ledger_reports_stale_and_duplicate_entries() {
    static ENTRIES: &[XfailEntry] = &[
        XfailEntry { id: "CB-1", case_key: "suite/a", reason: "evaluated" },
        XfailEntry { id: "CB-2", case_key: "suite/renamed", reason: "never evaluated" },
        XfailEntry { id: "CB-3", case_key: "other/x", reason: "another suite" },
    ];
    let ledger = XfailLedger::new(ENTRIES);
    let outcomes = [("suite/a", ledger.evaluate("suite/a", Err("still broken".to_owned()))), ("suite/b", ledger.evaluate("suite/b", Ok(())))];
    let errors = ledger.outcome_errors(&outcomes, "suite/");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("STALE XFAIL [suite/renamed]"), "{errors:?}");

    static DUPES: &[XfailEntry] =
        &[XfailEntry { id: "CB-1", case_key: "suite/a", reason: "one" }, XfailEntry { id: "CB-1", case_key: "suite/a", reason: "two" }];
    let dupes = XfailLedger::new(DUPES);
    let errors = dupes.outcome_errors(&[("suite/a", dupes.evaluate("suite/a", Err("x".to_owned())))], "suite/");
    assert!(errors.iter().any(|e| e.contains("DUPLICATE XFAIL [suite/a]")), "{errors:?}");
}
