#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Sub-method metamorphic and universal `ResultSheet` internal-coherence driver (`R28.17`).
//!
//! Drives every analysis through `Session::execute` and asserts typed `ResultSheet::lookup_scalar`
//! and `ResultCell` relations rather than display-string matching.

use std::collections::HashSet;

use curvebook_doc::{
    AnalysisKind, AnalysisKindId, AnalysisSpec, AncovaSpec, AreaUnderCurveSpec, BlandAltmanSpec, Cell, CmhSpec, ColumnDesignHint, CompetingRisksSpec,
    ContingencyMethod, ContingencySpec, CorrelationMethod, CurveCalculusOp, CurveCalculusSpec, DataSheet, DescriptiveSpec, ErrorCode,
    ErrorPropagationMode, FactorialAnovaSpec, FitMethod, FractionOfTotalSpec, FrequencyDistributionSpec, GlmFamily, GlmSpec, GroupedTable,
    ImportedSnapshotSpec, LeveneCenter, LeveneTestSpec, LinearRegressionSpec, ManovaSpec, MathTransformPreset, MonteCarloSpec, MultipleRowTestsSpec,
    MultipleVariablesTable, MultiplicitySpec, MultivariateSpec, NestedAnalysisSpec, NestedTable, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod,
    OutlierSpec, PValueStackSpec, PartsOfWholeTable, PassingBablokSpec, PcaRetentionRule, PowerAnalysisSpec, PowerEffectSpec, RepeatedMeasuresDesign,
    ResidualCovariance, ResultCell, ResultSheet, RocSpec, RowStatisticsSpec, SheetId, SimpleLogisticSpec, SplineLowessSpec, SubcolumnMode,
    SurvivalAnalysisSpec, TableArchetype, TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec, WeightingScheme, XyTable,
};
use curvebook_engine::Session;
use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};
use curvebook_testkit::metamorphic::{
    ALL_CONTINGENCY_METHODS, ALL_CORRELATION_METHODS, ALL_ONE_WAY_METHODS, ALL_TWO_GROUP_METHODS, KEY_NONLINEAR_EQUATIONS, RelationKind,
    STRESS_SHIFT_X, STRESS_SHIFT_Y, ScalarCheck, ScalarExpectation, TAME_SCALE_Y, TAME_SHIFT_X, TAME_SHIFT_Y, XfailEntry, XfailLedger, XfailOutcome,
    assert_result_sheet_coherent, build_column_sheet, build_mv_numeric_sheet, build_survival_sheet, check_failed_error_classification,
    check_methods_report_honesty, check_result_sheet_coherence, check_scalar_relation, lookup_applicability, one_way_sub_method_key,
    raw_replicates_to_mean_sd_n, stress_scale_y_factors, transform_insert_empty_interior_ar1_timepoint, transform_insert_empty_rows,
    transform_permute_rows, transform_scale_y, transform_shift_x, transform_shift_y, transform_swap_groups, two_group_sub_method_key,
    verify_applicability_table_exhaustiveness,
};
use serde_json::json;

use crate::common::{contingency_sheet, ok_cmd, rs, session_with};

/// Strict `xfail` ledger for open findings discovered by `R28.17`.
///
/// Any entry here is expected to fail; if it starts passing, the harness fails loudly so the
/// ledger entry is removed as soon as the tracked bug is fixed.
static XFAIL_ENTRIES: &[XfailEntry] = &[
    XfailEntry {
        id: "CB-R28-17-01",
        case_key: "two_group/unpaired_t/scale_y/stress/8e270",
        reason: "unpaired_t squares deviations without max-abs pre-scaling, overflowing at 2^900",
    },
    XfailEntry {
        id: "CB-R28-17-01",
        case_key: "two_group/unpaired_t/scale_y/stress/1e-200",
        reason: "unpaired_t squares deviations without max-abs pre-scaling, underflowing variance to 0 at 1e-200",
    },
    XfailEntry {
        id: "CB-R28-17-02",
        case_key: "two_group/welch_t/scale_y/stress/8e270",
        reason: "welch_t squares deviations without max-abs pre-scaling, overflowing df to NaN at 2^900",
    },
    XfailEntry {
        id: "CB-R28-17-02",
        case_key: "two_group/welch_t/scale_y/stress/1e-200",
        reason: "welch_t squares deviations without max-abs pre-scaling, underflowing variance to 0 at 1e-200",
    },
    XfailEntry {
        id: "CB-R28-17-03",
        case_key: "one_way/ordinary_anova/scale_y/stress/8e270",
        reason: "ordinary_anova SS overflows to Inf/NaN at 2^900 without max-abs pre-scaling",
    },
    XfailEntry {
        id: "CB-R28-17-03",
        case_key: "one_way/ordinary_anova/scale_y/stress/1e-200",
        reason: "ordinary_anova SS underflows to 0/0 (P=1) at 1e-200 without max-abs pre-scaling",
    },
    XfailEntry {
        id: "CB-R28-17-04",
        case_key: "one_way/brown_forsythe_and_welch/scale_y/stress/8e270",
        reason: "brown_forsythe_and_welch variance overflows at 2^900 without max-abs pre-scaling",
    },
    XfailEntry {
        id: "CB-R28-17-04",
        case_key: "one_way/brown_forsythe_and_welch/scale_y/stress/1e-200",
        reason: "brown_forsythe_and_welch variance underflows to NaN at 1e-200 without max-abs pre-scaling",
    },
    XfailEntry {
        id: "CB-R28-17-05",
        case_key: "one_way/repeated_measures/scale_y/stress/8e270",
        reason: "repeated_measures covariance matrix overflows at 2^900 without max-abs pre-scaling",
    },
    XfailEntry {
        id: "CB-R28-17-05",
        case_key: "one_way/repeated_measures/scale_y/stress/1e-200",
        reason: "repeated_measures SS underflows to 0/0 (P=1) at 1e-200 without max-abs pre-scaling",
    },
];

fn xfail_ledger() -> XfailLedger {
    XfailLedger::new(XFAIL_ENTRIES)
}

fn run_spec_on_sheet(sheet: DataSheet, kind: AnalysisKind) -> Result<ResultSheet, String> {
    let src_id = sheet.id.clone();
    let res_id = SheetId::new("res-meta");
    let spec = AnalysisSpec::new(res_id.clone(), src_id, kind).map_err(|e| format!("AnalysisSpec::new: {e}"))?;
    let mut session = session_with("R28.17", vec![sheet]);
    session.execute("analysis.run", json!({ "spec": spec, "allow_failed": true })).map_err(|e| format!("Session::execute(analysis.run): {e}"))?;
    Ok(rs(&session, res_id.as_str()).clone())
}

fn check_coherence_ok(sheet: &ResultSheet, label: &str) -> Result<(), String> {
    let violations = check_result_sheet_coherence(sheet);
    if violations.is_empty() {
        Ok(())
    } else {
        let msgs: Vec<String> = violations.iter().map(|v| format!("[{}] {}", v.code, v.detail)).collect();
        Err(format!("{label}: coherence violation(s): {}", msgs.join("; ")))
    }
}

fn primary_two_group_p_key(method: TwoGroupMethod) -> &'static str {
    match method {
        TwoGroupMethod::PairedSignTest => "p_value",
        TwoGroupMethod::ShiftFunction => "ShiftMedian",
        _ => "PValue",
    }
}

fn primary_one_way_p_key(method: OneWayMethod) -> &'static str {
    match method {
        OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf => "Welch P value",
        _ => "P value",
    }
}

fn shifted_two_group_method(method: TwoGroupMethod, shift: f64) -> TwoGroupMethod {
    match method {
        TwoGroupMethod::OneSampleT { hypothetical } => TwoGroupMethod::OneSampleT { hypothetical: hypothetical + shift },
        TwoGroupMethod::OneSampleWilcoxon { hypothetical } => TwoGroupMethod::OneSampleWilcoxon { hypothetical: hypothetical + shift },
        other => other,
    }
}

fn scaled_two_group_method(method: TwoGroupMethod, scale: f64) -> TwoGroupMethod {
    match method {
        TwoGroupMethod::OneSampleT { hypothetical } => TwoGroupMethod::OneSampleT { hypothetical: hypothetical * scale },
        TwoGroupMethod::OneSampleWilcoxon { hypothetical } => TwoGroupMethod::OneSampleWilcoxon { hypothetical: hypothetical * scale },
        TwoGroupMethod::OneSampleRatioT { hypothetical } => TwoGroupMethod::OneSampleRatioT { hypothetical: hypothetical * scale },
        other => other,
    }
}

fn build_xy_single(id: &str, xs: &[f64], ys: &[f64]) -> DataSheet {
    let mut t = XyTable::new(SubcolumnMode::Single, 1, xs.len()).unwrap();
    t.data_sets[0].title = "Y".to_owned();
    for (i, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
        t.x_cells[i][0] = Cell::number(x);
        t.data_sets[0].cells[i][0] = Cell::number(y);
    }
    DataSheet::new(SheetId::new(id), "XY", TableArchetype::Xy(t)).unwrap()
}

fn build_xy_replicates(id: &str, xs: &[f64], reps: &[&[f64]]) -> DataSheet {
    let n_rep = reps.first().map_or(1, |r| r.len());
    let mut t = XyTable::new(SubcolumnMode::RawReplicates(n_rep), 1, xs.len()).unwrap();
    t.data_sets[0].title = "Y".to_owned();
    for (i, (&x, row_vals)) in xs.iter().zip(reps.iter()).enumerate() {
        t.x_cells[i][0] = Cell::number(x);
        for (j, &v) in row_vals.iter().enumerate() {
            t.data_sets[0].cells[i][j] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), "XY Reps", TableArchetype::Xy(t)).unwrap()
}

// ---------------------------------------------------------------------------
// 1. Exhaustiveness guard
// ---------------------------------------------------------------------------

#[test]
fn metamorphic_applicability_table_exhaustively_covers_all_kinds_and_core_enums() {
    assert_eq!(verify_applicability_table_exhaustiveness(), Ok(()));
    assert_eq!(AnalysisKindId::ALL.len(), 33);
    assert_eq!(ALL_TWO_GROUP_METHODS.len(), 15);
    assert_eq!(ALL_ONE_WAY_METHODS.len(), 8);
    assert_eq!(ALL_CONTINGENCY_METHODS.len(), 9);
    assert_eq!(ALL_CORRELATION_METHODS.len(), 3);
    assert!(KEY_NONLINEAR_EQUATIONS.contains(&"polynomial_2"));
    assert!(KEY_NONLINEAR_EQUATIONS.contains(&"polynomial_3"));
}

// ---------------------------------------------------------------------------
// 2. TwoGroupMethod (all 14 variants): tame + stress Shift Y, Scale Y (2^900 / 1e-200),
//    Row permutation, Group swap, Empty row insertion, Raw <-> Mean/SD/N
// ---------------------------------------------------------------------------

#[test]
fn metamorphic_two_group_all_14_methods_tame_and_stress() {
    let ledger = xfail_ledger();
    let mut outcomes: Vec<(String, XfailOutcome)> = Vec::new();

    let base_sheet = build_column_sheet(
        "col-2g",
        "TwoGroup",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("Control", &[10.4, 11.8, 9.7, 12.1, 10.9, 11.3, 9.9, 11.5]), ("Treated", &[14.2, 16.5, 13.8, 16.3, 14.4, 16.2, 13.5, 15.2])],
    )
    .unwrap();

    for method in ALL_TWO_GROUP_METHODS {
        let sub = two_group_sub_method_key(method);
        let row = lookup_applicability(AnalysisKindId::TwoGroupComparison, sub).unwrap();
        let p_key = primary_two_group_p_key(method);

        let base_kind = AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..TwoGroupSpec::default() });
        let base_res = run_spec_on_sheet(base_sheet.clone(), base_kind.clone()).unwrap();
        assert_result_sheet_coherent(&base_res, &format!("two_group/{sub}/base"));

        // Shift Y (tame + stress)
        if row.applicability_of(RelationKind::ShiftY).is_applicable() {
            for (tier, shifts, rtol) in [("tame", TAME_SHIFT_Y, 1e-9), ("stress", STRESS_SHIFT_Y, 1e-5)] {
                for &shift in shifts {
                    let case_key = format!("two_group/{sub}/shift_y/{tier}/{shift:+.0e}");
                    let shifted_sheet = transform_shift_y(&base_sheet, shift, &[]);
                    let kind =
                        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: shifted_two_group_method(method, shift), ..TwoGroupSpec::default() });
                    let res = run_spec_on_sheet(shifted_sheet, kind).and_then(|tr| {
                        check_coherence_ok(&tr, &case_key)?;
                        check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-7, rtol), &case_key)
                    });
                    outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
                }
            }
        }

        // Scale Y (tame + stress up to 2^900 / 1e-200)
        if row.applicability_of(RelationKind::ScaleY).is_applicable() {
            let stress_scales = stress_scale_y_factors();
            for (tier, scales, atol, rtol) in [("tame", TAME_SCALE_Y, 1e-9, 1e-9), ("stress", stress_scales.as_slice(), 1e-7, 1e-6)] {
                for &scale in scales {
                    let case_key = format!("two_group/{sub}/scale_y/{tier}/{scale:.0e}");
                    let scaled_sheet = transform_scale_y(&base_sheet, scale, &[]);
                    let kind =
                        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: scaled_two_group_method(method, scale), ..TwoGroupSpec::default() });
                    let res = run_spec_on_sheet(scaled_sheet, kind).and_then(|tr| {
                        check_coherence_ok(&tr, &case_key)?;
                        let check = if method == TwoGroupMethod::ShiftFunction {
                            ScalarCheck {
                                key: p_key,
                                data_set_index: None,
                                expectation: ScalarExpectation::ScaledBy(scale),
                                abs_tol: atol,
                                rel_tol: rtol,
                            }
                        } else {
                            ScalarCheck::invariant(p_key, None, atol, rtol)
                        };
                        check_scalar_relation(&base_res, &tr, &check, &case_key)
                    });
                    outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
                }
            }
        }

        // Row permutation
        if row.applicability_of(RelationKind::RowPermutation).is_applicable() {
            let case_key = format!("two_group/{sub}/row_perm");
            let perm_sheet = transform_permute_rows(&base_sheet, 0x2817_0001);
            let res = run_spec_on_sheet(perm_sheet, base_kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-11, 1e-11), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }

        // Group swap (p-value invariant; signed t negated; geometric ratio inverted)
        if row.applicability_of(RelationKind::GroupSwap).is_applicable() {
            let case_key = format!("two_group/{sub}/group_swap");
            let swapped_sheet = transform_swap_groups(&base_sheet, 0, 1);
            let res = run_spec_on_sheet(swapped_sheet, base_kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                let primary_check = if method == TwoGroupMethod::ShiftFunction {
                    ScalarCheck { key: p_key, data_set_index: None, expectation: ScalarExpectation::Negated, abs_tol: 1e-10, rel_tol: 1e-10 }
                } else {
                    ScalarCheck::invariant(p_key, None, 1e-10, 1e-10)
                };
                check_scalar_relation(&base_res, &tr, &primary_check, &case_key)?;
                if base_res.lookup_scalar("t", None).is_some() {
                    check_scalar_relation(
                        &base_res,
                        &tr,
                        &ScalarCheck { key: "t", data_set_index: None, expectation: ScalarExpectation::Negated, abs_tol: 1e-10, rel_tol: 1e-10 },
                        &case_key,
                    )?;
                }
                if base_res.lookup_scalar("GeometricMeanRatio", None).is_some() {
                    check_scalar_relation(
                        &base_res,
                        &tr,
                        &ScalarCheck {
                            key: "GeometricMeanRatio",
                            data_set_index: None,
                            expectation: ScalarExpectation::Reciprocal,
                            abs_tol: 1e-10,
                            rel_tol: 1e-10,
                        },
                        &case_key,
                    )?;
                }
                Ok(())
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }

        // Empty row insertion (no-op)
        if row.applicability_of(RelationKind::EmptyRowInsertion).is_applicable() {
            let case_key = format!("two_group/{sub}/empty_row");
            let padded_sheet = transform_insert_empty_rows(&base_sheet, &[0, 3, 7]);
            let res = run_spec_on_sheet(padded_sheet, base_kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-12, 1e-12), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }

        // Raw replicates <-> Mean/SD/N equivalence
        if row.applicability_of(RelationKind::RawReplicatesVsMeanSdN).is_applicable() {
            let case_key = format!("two_group/{sub}/raw_vs_mean_sd_n");
            let summary_sheet = raw_replicates_to_mean_sd_n(&base_sheet).unwrap();
            let res = run_spec_on_sheet(summary_sheet, base_kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-10, 1e-10), &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant("t", None, 1e-10, 1e-10), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }
    }

    let refs: Vec<(&str, XfailOutcome)> = outcomes.iter().map(|(k, o)| (k.as_str(), o.clone())).collect();
    ledger.assert_outcomes(&refs, "metamorphic_two_group_all_14_methods");
}

// ---------------------------------------------------------------------------
// 3. OneWayMethod (all 8 variants) + AR(1) EmptyRowInsertion vs EmptyInteriorAr1Timepoint
// ---------------------------------------------------------------------------

#[test]
fn metamorphic_one_way_all_8_methods_and_ar1_interior_gap_split() {
    let ledger = xfail_ledger();
    let mut outcomes: Vec<(String, XfailOutcome)> = Vec::new();

    let base_sheet = build_column_sheet(
        "col-1w",
        "OneWay",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("T0", &[10.2, 11.4, 9.8, 12.1, 10.7, 11.9, 10.1]),
            ("T1", &[13.5, 14.9, 12.7, 15.8, 13.9, 15.2, 13.1]),
            ("T2", &[18.1, 20.3, 17.4, 21.2, 18.8, 19.9, 17.8]),
        ],
    )
    .unwrap();

    for method in ALL_ONE_WAY_METHODS {
        let sub = one_way_sub_method_key(method);
        let row = lookup_applicability(AnalysisKindId::OneWayAnova, sub).unwrap();
        let p_key = primary_one_way_p_key(method);

        let base_kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec { method, ..OneWayAnovaSpec::default() });
        let base_res = run_spec_on_sheet(base_sheet.clone(), base_kind.clone()).unwrap();
        assert_result_sheet_coherent(&base_res, &format!("one_way/{sub}/base"));

        if row.applicability_of(RelationKind::ShiftY).is_applicable() {
            for (tier, shifts, rtol) in [("tame", TAME_SHIFT_Y, 1e-8), ("stress", STRESS_SHIFT_Y, 1e-5)] {
                for &shift in shifts {
                    let case_key = format!("one_way/{sub}/shift_y/{tier}/{shift:+.0e}");
                    let res = run_spec_on_sheet(transform_shift_y(&base_sheet, shift, &[]), base_kind.clone()).and_then(|tr| {
                        check_coherence_ok(&tr, &case_key)?;
                        check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-7, rtol), &case_key)
                    });
                    outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
                }
            }
        }

        if row.applicability_of(RelationKind::ScaleY).is_applicable() {
            let stress_scales = stress_scale_y_factors();
            for (tier, scales, atol, rtol) in [("tame", TAME_SCALE_Y, 1e-8, 1e-8), ("stress", stress_scales.as_slice(), 1e-6, 1e-5)] {
                for &scale in scales {
                    let case_key = format!("one_way/{sub}/scale_y/{tier}/{scale:.0e}");
                    let res = run_spec_on_sheet(transform_scale_y(&base_sheet, scale, &[]), base_kind.clone()).and_then(|tr| {
                        check_coherence_ok(&tr, &case_key)?;
                        check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, atol, rtol), &case_key)
                    });
                    outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
                }
            }
        }

        if row.applicability_of(RelationKind::RowPermutation).is_applicable() {
            let case_key = format!("one_way/{sub}/row_perm");
            let res = run_spec_on_sheet(transform_permute_rows(&base_sheet, 0x2817_0002), base_kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-10, 1e-10), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }

        if row.applicability_of(RelationKind::GroupSwap).is_applicable() {
            let case_key = format!("one_way/{sub}/group_swap");
            let res = run_spec_on_sheet(transform_swap_groups(&base_sheet, 0, 2), base_kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-10, 1e-10), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }

        if row.applicability_of(RelationKind::EmptyRowInsertion).is_applicable() {
            let case_key = format!("one_way/{sub}/empty_row");
            let res = run_spec_on_sheet(transform_insert_empty_rows(&base_sheet, &[0, 3]), base_kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-11, 1e-11), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }

        if row.applicability_of(RelationKind::RawReplicatesVsMeanSdN).is_applicable() {
            let case_key = format!("one_way/{sub}/raw_vs_mean_sd_n");
            let summary_sheet = raw_replicates_to_mean_sd_n(&base_sheet).unwrap();
            let res = run_spec_on_sheet(summary_sheet, base_kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-9, 1e-9), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }
    }

    // Split check: EmptyRowInsertion (no-op) vs EmptyInteriorAr1Timepoint (lag increases, changes fit)
    let ar1_sheet = build_column_sheet(
        "col-ar1",
        "AR1",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("Day 0", &[10.0, 14.2, 8.5, 16.1, 11.3, 13.8, 9.2, 15.0]),
            ("Day 1", &[11.4, 15.1, 9.7, 17.0, 12.1, 14.9, 10.6, 15.9]),
            ("Day 2", &[13.8, 16.4, 11.2, 18.2, 14.3, 15.5, 12.4, 17.3]),
            ("Day 3", &[15.2, 18.1, 13.9, 19.4, 16.0, 17.8, 14.1, 18.9]),
        ],
    )
    .unwrap();
    let ar1_kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
        mixed_effects_reml: true,
        residual_covariance: ResidualCovariance::Ar1,
        ..OneWayAnovaSpec::default()
    });
    let ar1_base = run_spec_on_sheet(ar1_sheet.clone(), ar1_kind.clone()).unwrap();
    assert_result_sheet_coherent(&ar1_base, "one_way/ar1/base");

    // 1. Empty row insertion is a strict no-op on AR(1)
    let case_empty_row = "one_way/repeated_measures_ar1/empty_row_noop".to_owned();
    let res_empty = run_spec_on_sheet(transform_insert_empty_rows(&ar1_sheet, &[2, 5]), ar1_kind.clone()).and_then(|tr| {
        check_coherence_ok(&tr, &case_empty_row)?;
        check_scalar_relation(&ar1_base, &tr, &ScalarCheck::invariant("REML rho (AR1)", None, 1e-10, 1e-10), &case_empty_row)?;
        check_scalar_relation(&ar1_base, &tr, &ScalarCheck::invariant("REML AIC", None, 1e-10, 1e-10), &case_empty_row)
    });
    outcomes.push((case_empty_row.clone(), ledger.evaluate(&case_empty_row, res_empty)));

    // 2. Empty interior AR(1) timepoint on Grouped RM AR(1) (CB-002): inserting an all-missing
    //    interior timepoint row increases lag |i - j| across the gap and changes the AR(1) fit.
    let mut grp_ar1 = GroupedTable::new(SubcolumnMode::RawReplicates(6), 2, 4).unwrap();
    grp_ar1.row_titles = vec!["T0".to_owned(), "T1".to_owned(), "T2".to_owned(), "T3".to_owned()];
    grp_ar1.data_sets[0].title = "Ctrl".to_owned();
    grp_ar1.data_sets[1].title = "Drug".to_owned();
    let base_vals: [[[f64; 6]; 4]; 2] = [
        [
            [10.0, 14.2, 8.5, 16.1, 11.3, 13.8],
            [11.4, 15.1, 9.7, 17.0, 12.1, 14.9],
            [13.8, 16.4, 11.2, 18.2, 14.3, 15.5],
            [15.2, 18.1, 13.9, 19.4, 16.0, 17.8],
        ],
        [
            [10.5, 14.8, 9.1, 16.5, 11.9, 14.1],
            [13.0, 17.2, 11.4, 18.9, 14.2, 16.8],
            [16.1, 19.5, 14.3, 21.4, 17.1, 19.2],
            [18.9, 22.0, 17.2, 24.1, 20.3, 21.9],
        ],
    ];
    for g in 0..2 {
        for r in 0..4 {
            for s in 0..6 {
                grp_ar1.data_sets[g].cells[r][s] = Cell::number(base_vals[g][r][s]);
            }
        }
    }
    let grp_ar1_sheet = DataSheet::new(SheetId::new("grp-ar1"), "GroupedAR1", TableArchetype::Grouped(grp_ar1)).unwrap();
    let fac_ar1_kind = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        mixed_effects_reml: true,
        residual_covariance: ResidualCovariance::Ar1,
        ..FactorialAnovaSpec::default()
    });
    let fac_ar1_base = run_spec_on_sheet(grp_ar1_sheet.clone(), fac_ar1_kind.clone()).unwrap();
    assert_result_sheet_coherent(&fac_ar1_base, "factorial/ar1/base");
    let case_ar1_gap = "one_way/repeated_measures_ar1/empty_interior_timepoint".to_owned();
    let gapped = transform_insert_empty_interior_ar1_timepoint(&grp_ar1_sheet, 2, "T1.5 (missing)").unwrap();
    let res_gap = run_spec_on_sheet(gapped, fac_ar1_kind).and_then(|tr| {
        check_coherence_ok(&tr, &case_ar1_gap)?;
        check_scalar_relation(
            &fac_ar1_base,
            &tr,
            &ScalarCheck {
                key: "REML rho (AR1)",
                data_set_index: None,
                expectation: ScalarExpectation::DiffersByAtLeast(1e-4),
                abs_tol: 0.0,
                rel_tol: 0.0,
            },
            &case_ar1_gap,
        )
    });
    outcomes.push((case_ar1_gap.clone(), ledger.evaluate(&case_ar1_gap, res_gap)));

    let refs: Vec<(&str, XfailOutcome)> = outcomes.iter().map(|(k, o)| (k.as_str(), o.clone())).collect();
    ledger.assert_outcomes(&refs, "metamorphic_one_way_all_8_methods_and_ar1");
}

// ---------------------------------------------------------------------------
// 4. ContingencyMethod (all 9 variants)
// ---------------------------------------------------------------------------

#[test]
fn metamorphic_contingency_all_9_methods() {
    let ledger = xfail_ledger();
    let mut outcomes: Vec<(String, XfailOutcome)> = Vec::new();

    let tab_2x2 = contingency_sheet("ct-2x2", "2x2", &["Exposed", "Unexposed"], &["Disease", "Healthy"], &[&[18.0, 6.0], &[7.0, 21.0]]);
    let tab_2x3 = contingency_sheet("ct-2x3", "2x3", &["Low", "Medium", "High"], &["Event", "NoEvent"], &[&[5.0, 12.0, 22.0], &[25.0, 18.0, 8.0]]);
    let tab_fleiss = contingency_sheet(
        "ct-fleiss",
        "Fleiss",
        &["S1", "S2", "S3", "S4", "S5", "S6"],
        &["CatA", "CatB", "CatC"],
        &[&[4.0, 1.0, 0.0], &[0.0, 5.0, 0.0], &[1.0, 0.0, 4.0], &[5.0, 0.0, 0.0], &[0.0, 4.0, 1.0], &[0.0, 1.0, 4.0]],
    );
    let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
    pow.slice_labels = vec!["Success".to_owned(), "Failure".to_owned()];
    pow.data_sets[0].cells[0][0] = Cell::number(18.0);
    pow.data_sets[0].cells[1][0] = Cell::number(7.0);
    let tab_binom = DataSheet::new(SheetId::new("pow-binom"), "Binom", TableArchetype::PartsOfWhole(pow)).unwrap();

    for method in ALL_CONTINGENCY_METHODS {
        let sub = curvebook_testkit::metamorphic::contingency_sub_method_key(method);
        let row = lookup_applicability(AnalysisKindId::Contingency, sub).unwrap();
        let (sheet, p_key) = match method {
            ContingencyMethod::PearsonChiSquare { .. } => (tab_2x2.clone(), "Chi-square P value"),
            ContingencyMethod::LikelihoodRatioG2 => (tab_2x2.clone(), "G-squared"),
            ContingencyMethod::FisherExact => (tab_2x2.clone(), "Fisher's exact P"),
            ContingencyMethod::BarnardExact => (tab_2x2.clone(), "Barnard's exact P"),
            ContingencyMethod::CochranArmitageTrend => (tab_2x3.clone(), "Chi-square P value"),
            ContingencyMethod::McNemarPaired => (tab_2x2.clone(), "McNemar exact P"),
            ContingencyMethod::CohenKappa { .. } => (tab_2x2.clone(), "p_value"),
            ContingencyMethod::FleissKappa => (tab_fleiss.clone(), "p_value"),
            ContingencyMethod::ExactBinomial => (tab_binom.clone(), "p_value"),
        };

        let kind = AnalysisKind::Contingency(ContingencySpec { method, ..ContingencySpec::default() });
        let base_res = run_spec_on_sheet(sheet.clone(), kind.clone()).unwrap();
        assert_result_sheet_coherent(&base_res, &format!("contingency/{sub}/base"));

        if row.applicability_of(RelationKind::RowPermutation).is_applicable() {
            let case_key = format!("contingency/{sub}/row_perm");
            let res = run_spec_on_sheet(transform_permute_rows(&sheet, 0x2817_0003), kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-10, 1e-10), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }

        if row.applicability_of(RelationKind::GroupSwap).is_applicable() {
            let case_key = format!("contingency/{sub}/group_swap");
            let res = run_spec_on_sheet(transform_swap_groups(&sheet, 0, 1), kind.clone()).and_then(|tr| {
                check_coherence_ok(&tr, &case_key)?;
                check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant(p_key, None, 1e-10, 1e-10), &case_key)
            });
            outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
        }
    }

    let refs: Vec<(&str, XfailOutcome)> = outcomes.iter().map(|(k, o)| (k.as_str(), o.clone())).collect();
    ledger.assert_outcomes(&refs, "metamorphic_contingency_all_9_methods");
}

// ---------------------------------------------------------------------------
// 5. CorrelationMethod (all 3 variants) + CB-171 (perfect rank P > 0) + CB-172 (diagonal)
// ---------------------------------------------------------------------------

fn corr_cell_r(sheet: &ResultSheet, i: usize, j: usize) -> Result<f64, String> {
    let tab = sheet.tabs.iter().find(|t| t.id == "corr-matrix-r").ok_or("missing corr-matrix-r tab")?;
    tab.rows.get(i).and_then(|r| r.get(j)).and_then(ResultCell::as_f64).ok_or_else(|| format!("missing r[{i},{j}]"))
}

fn corr_cell_p(sheet: &ResultSheet, i: usize, j: usize) -> Result<f64, String> {
    let tab = sheet.tabs.iter().find(|t| t.id == "corr-matrix-p").ok_or("missing corr-matrix-p tab")?;
    match tab.rows.get(i).and_then(|r| r.get(j)) {
        Some(ResultCell::PValue { raw, .. }) => Ok(*raw),
        other => Err(format!("expected PValue at corr-matrix-p[{i},{j}], got {other:?}")),
    }
}

#[test]
fn metamorphic_correlation_all_3_methods_and_cb171_cb172() {
    let ledger = xfail_ledger();
    let mut outcomes: Vec<(String, XfailOutcome)> = Vec::new();

    let mv = build_mv_numeric_sheet(
        "mv-corr",
        "Corr",
        &[
            ("V1", &[1.0, 2.5, 3.1, 4.8, 5.2, 6.9, 7.4, 8.8]),
            ("V2", &[2.2, 4.9, 5.8, 8.7, 10.1, 13.5, 14.0, 17.2]),
            ("V3", &[9.0, 7.1, 8.4, 5.2, 6.0, 3.3, 4.1, 1.9]),
        ],
    )
    .unwrap();

    for method in ALL_CORRELATION_METHODS {
        let sub = curvebook_testkit::metamorphic::correlation_sub_method_key(method);
        let kind = AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(method) });
        let base_res = run_spec_on_sheet(mv.clone(), kind.clone()).unwrap();
        assert_result_sheet_coherent(&base_res, &format!("corr/{sub}/base"));
        let base_r01 = corr_cell_r(&base_res, 0, 1).unwrap();
        let base_p01 = corr_cell_p(&base_res, 0, 1).unwrap();

        // Shift Y (tame + stress)
        for (tier, shifts, tol) in [("tame", TAME_SHIFT_Y, 1e-10), ("stress", STRESS_SHIFT_Y, 1e-6)] {
            for &shift in shifts {
                let case_key = format!("corr/{sub}/shift_y/{tier}/{shift:+.0e}");
                let res = run_spec_on_sheet(transform_shift_y(&mv, shift, &[]), kind.clone()).and_then(|tr| {
                    check_coherence_ok(&tr, &case_key)?;
                    let r01 = corr_cell_r(&tr, 0, 1)?;
                    let p01 = corr_cell_p(&tr, 0, 1)?;
                    if (r01 - base_r01).abs() > tol || (p01 - base_p01).abs() > tol {
                        return Err(format!("r01={r01} vs {base_r01}, p01={p01} vs {base_p01}"));
                    }
                    Ok(())
                });
                outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
            }
        }

        // Scale Y (tame + stress 2^900 / 1e-200)
        let stress_scales = stress_scale_y_factors();
        for (tier, scales, tol) in [("tame", TAME_SCALE_Y, 1e-10), ("stress", stress_scales.as_slice(), 1e-7)] {
            for &scale in scales {
                let case_key = format!("corr/{sub}/scale_y/{tier}/{scale:.0e}");
                let res = run_spec_on_sheet(transform_scale_y(&mv, scale, &[]), kind.clone()).and_then(|tr| {
                    check_coherence_ok(&tr, &case_key)?;
                    let r01 = corr_cell_r(&tr, 0, 1)?;
                    if (r01 - base_r01).abs() > tol {
                        return Err(format!("r01={r01} vs {base_r01}"));
                    }
                    Ok(())
                });
                outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
            }
        }

        // Row permutation + empty row insertion
        let case_perm = format!("corr/{sub}/row_perm");
        let res_perm = run_spec_on_sheet(transform_permute_rows(&mv, 0x2817_0004), kind.clone()).and_then(|tr| {
            check_coherence_ok(&tr, &case_perm)?;
            let r01 = corr_cell_r(&tr, 0, 1)?;
            if (r01 - base_r01).abs() > 1e-12 {
                return Err(format!("r01={r01} vs {base_r01}"));
            }
            Ok(())
        });
        outcomes.push((case_perm.clone(), ledger.evaluate(&case_perm, res_perm)));

        let case_empty = format!("corr/{sub}/empty_row");
        let res_empty = run_spec_on_sheet(transform_insert_empty_rows(&mv, &[0, 4]), kind.clone()).and_then(|tr| {
            check_coherence_ok(&tr, &case_empty)?;
            let r01 = corr_cell_r(&tr, 0, 1)?;
            if (r01 - base_r01).abs() > 1e-12 {
                return Err(format!("r01={r01} vs {base_r01}"));
            }
            Ok(())
        });
        outcomes.push((case_empty.clone(), ledger.evaluate(&case_empty, res_empty)));
    }

    // CB-171: Perfect rank-order Spearman on n = 5 must return exact P > 0 (never 0.0)
    let perf =
        build_mv_numeric_sheet("mv-perf", "PerfectRank", &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("B", &[10.0, 20.0, 30.0, 40.0, 50.0])]).unwrap();
    let perf_res = run_spec_on_sheet(
        perf,
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::Spearman) }),
    )
    .unwrap();
    assert_result_sheet_coherent(&perf_res, "cb171_spearman_perfect_rank_n5");
    let p_perf = corr_cell_p(&perf_res, 0, 1).unwrap();
    assert!(p_perf > 0.0, "CB-171: finite-sample Spearman P must be strictly > 0, got {p_perf}");

    let refs: Vec<(&str, XfailOutcome)> = outcomes.iter().map(|(k, o)| (k.as_str(), o.clone())).collect();
    ledger.assert_outcomes(&refs, "metamorphic_correlation_all_3_methods");
}

// ---------------------------------------------------------------------------
// 6. NonlinearRegression key equations (Shift X 1990/45_000/1e6/1.7e9, CB-070, CB-071)
// ---------------------------------------------------------------------------

#[test]
fn metamorphic_nonlinear_equations_shift_x_and_raw_vs_mean_sd_n_cb070_cb071() {
    let ledger = xfail_ledger();
    let mut outcomes: Vec<(String, XfailOutcome)> = Vec::new();

    // Polynomial & line Shift X across [1990, 45_000, 1e6, 1.7e9]
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let ys_poly: Vec<f64> = xs.iter().map(|&x| 2.0 + 1.5 * x - 0.25 * x * x + 0.03 * x * x * x + 0.05 * (x % 2.0)).collect();
    let xy_poly = build_xy_single("xy-poly", &xs, &ys_poly);

    for eq_id in ["straight_line", "polynomial_2", "polynomial_3", "centered_poly_2", "centered_poly_3"] {
        let kind = AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new(eq_id)));
        let base_res = run_spec_on_sheet(xy_poly.clone(), kind.clone()).unwrap();
        assert_result_sheet_coherent(&base_res, &format!("nl/{eq_id}/base"));

        for (tier, shifts, rtol) in [("tame", TAME_SHIFT_X, 1e-6), ("stress", STRESS_SHIFT_X, 1e-4)] {
            for &shift in shifts {
                let case_key = format!("nl/{eq_id}/shift_x/{tier}/{shift:.1e}");
                let res = run_spec_on_sheet(transform_shift_x(&xy_poly, shift, &[]), kind.clone()).and_then(|tr| {
                    check_coherence_ok(&tr, &case_key)?;
                    check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant("R2", None, 1e-6, rtol), &case_key)?;
                    check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant("RMSE", None, 1e-6, rtol), &case_key)
                });
                outcomes.push((case_key.clone(), ledger.evaluate(&case_key, res)));
            }
        }

        // Row permutation + Empty row insertion
        let case_perm = format!("nl/{eq_id}/row_perm");
        let res_perm = run_spec_on_sheet(transform_permute_rows(&xy_poly, 0x2817_0005), kind.clone()).and_then(|tr| {
            check_coherence_ok(&tr, &case_perm)?;
            check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant("R2", None, 1e-9, 1e-9), &case_perm)
        });
        outcomes.push((case_perm.clone(), ledger.evaluate(&case_perm, res_perm)));

        let case_empty = format!("nl/{eq_id}/empty_row");
        let res_empty = run_spec_on_sheet(transform_insert_empty_rows(&xy_poly, &[0, 4]), kind.clone()).and_then(|tr| {
            check_coherence_ok(&tr, &case_empty)?;
            check_scalar_relation(&base_res, &tr, &ScalarCheck::invariant("R2", None, 1e-10, 1e-10), &case_empty)
        });
        outcomes.push((case_empty.clone(), ledger.evaluate(&case_empty, res_empty)));
    }

    // Exercise remaining KEY_NONLINEAR_EQUATIONS (log_agonist_vs_response_4pl, exponential_growth, michaelis_menten)
    let xy_4pl = build_xy_single("xy-4pl", &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0], &[10.2, 12.1, 25.4, 54.8, 84.1, 95.3, 98.9]);
    let r_4pl =
        run_spec_on_sheet(xy_4pl.clone(), AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl")))).unwrap();
    assert_result_sheet_coherent(&r_4pl, "nl/log_agonist_vs_response_4pl/base");
    let r_4pl_perm = run_spec_on_sheet(
        transform_permute_rows(&xy_4pl, 0x2817_0006),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )
    .unwrap();
    check_scalar_relation(&r_4pl, &r_4pl_perm, &ScalarCheck::invariant("R2", None, 1e-8, 1e-8), "nl/4pl/perm").unwrap();

    let xy_mm = build_xy_single("xy-mm", &[0.5, 1.0, 2.0, 5.0, 10.0, 25.0, 50.0], &[16.5, 28.4, 44.1, 66.2, 79.8, 91.2, 95.5]);
    let r_mm = run_spec_on_sheet(xy_mm.clone(), AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("michaelis_menten")))).unwrap();
    assert_result_sheet_coherent(&r_mm, "nl/michaelis_menten/base");
    let r_mm_scaled = run_spec_on_sheet(
        transform_scale_y(&xy_mm, 3.5, &[]),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("michaelis_menten"))),
    )
    .unwrap();
    check_scalar_relation(&r_mm, &r_mm_scaled, &ScalarCheck::invariant("R2", None, 1e-8, 1e-8), "nl/mm/scale").unwrap();

    // CB-070: Poisson regression Raw replicates <-> Mean/SD/N equivalence on exponential_growth
    let xy_pois_raw = build_xy_replicates(
        "xy-pois",
        &[0.0, 1.0, 2.0, 3.0, 4.0],
        &[&[8.0, 10.0, 11.0, 11.0], &[15.0, 18.0, 19.0, 20.0], &[29.0, 32.0, 34.0, 37.0], &[55.0, 60.0, 62.0, 67.0], &[105.0, 112.0, 118.0, 121.0]],
    );
    let xy_pois_summary = raw_replicates_to_mean_sd_n(&xy_pois_raw).unwrap();
    let mut pois_spec = NonlinearFitSpec::new("exponential_growth");
    pois_spec.method = FitMethod::PoissonDeviance;
    let pois_raw_res = run_spec_on_sheet(xy_pois_raw, AnalysisKind::NonlinearRegression(Box::new(pois_spec.clone()))).unwrap();
    let pois_sum_res = run_spec_on_sheet(xy_pois_summary, AnalysisKind::NonlinearRegression(Box::new(pois_spec))).unwrap();
    assert_result_sheet_coherent(&pois_raw_res, "cb070/poisson/raw");
    assert_result_sheet_coherent(&pois_sum_res, "cb070/poisson/summary");
    let case_cb070 = "nl/exponential_growth/cb070_poisson_raw_vs_mean_sd_n".to_owned();
    let res_cb070 = check_scalar_relation(&pois_raw_res, &pois_sum_res, &ScalarCheck::invariant("Y0", None, 1e-6, 1e-5), &case_cb070)
        .and_then(|()| check_scalar_relation(&pois_raw_res, &pois_sum_res, &ScalarCheck::invariant("k", None, 1e-6, 1e-5), &case_cb070));
    outcomes.push((case_cb070.clone(), ledger.evaluate(&case_cb070, res_cb070)));

    // CB-071: 1/SD^2 weighting on equal-SD Mean/SD/N rows must agree with unweighted OLS
    let mut eq_sd_tbl = XyTable::new(SubcolumnMode::MeanSdN, 1, 5).unwrap();
    for (i, &(x, mean, n)) in [(1.0, 5.2, 4.0), (2.0, 7.9, 4.0), (3.0, 11.4, 4.0), (4.0, 13.8, 4.0), (5.0, 17.5, 4.0)].iter().enumerate() {
        eq_sd_tbl.x_cells[i][0] = Cell::number(x);
        eq_sd_tbl.data_sets[0].cells[i][0] = Cell::number(mean);
        eq_sd_tbl.data_sets[0].cells[i][1] = Cell::number(1.25); // identical SD across rows
        eq_sd_tbl.data_sets[0].cells[i][2] = Cell::number(n);
    }
    let eq_sd_sheet = DataSheet::new(SheetId::new("xy-eqsd"), "EqualSD", TableArchetype::Xy(eq_sd_tbl)).unwrap();
    let mut w_unweighted = NonlinearFitSpec::new("straight_line");
    w_unweighted.weighting = WeightingScheme::None;
    let mut w_inv_sd2 = NonlinearFitSpec::new("straight_line");
    w_inv_sd2.weighting = WeightingScheme::ObservedSd;
    let unw_res = run_spec_on_sheet(eq_sd_sheet.clone(), AnalysisKind::NonlinearRegression(Box::new(w_unweighted))).unwrap();
    let inv_res = run_spec_on_sheet(eq_sd_sheet, AnalysisKind::NonlinearRegression(Box::new(w_inv_sd2))).unwrap();
    assert_result_sheet_coherent(&unw_res, "cb071/unweighted");
    assert_result_sheet_coherent(&inv_res, "cb071/inv_sd2");
    let case_cb071 = "nl/straight_line/cb071_inv_sd2_equal_sd_matches_unweighted".to_owned();
    let res_cb071 = check_scalar_relation(&unw_res, &inv_res, &ScalarCheck::invariant("Slope", None, 1e-8, 1e-8), &case_cb071)
        .and_then(|()| check_scalar_relation(&unw_res, &inv_res, &ScalarCheck::invariant("YIntercept", None, 1e-8, 1e-8), &case_cb071));
    outcomes.push((case_cb071.clone(), ledger.evaluate(&case_cb071, res_cb071)));

    let refs: Vec<(&str, XfailOutcome)> = outcomes.iter().map(|(k, o)| (k.as_str(), o.clone())).collect();
    ledger.assert_outcomes(&refs, "metamorphic_nonlinear_equations");
}

// ---------------------------------------------------------------------------
// 7. All 33 AnalysisKindId variants executed through Session::execute + coherence pass
// ---------------------------------------------------------------------------

#[test]
fn metamorphic_all_33_analysis_kinds_coherence_and_relations() {
    let mut covered: HashSet<AnalysisKindId> = HashSet::new();

    let mut exercise = |sheet: DataSheet, kind: AnalysisKind, label: &str| -> ResultSheet {
        let kid = AnalysisKindId::from_kind(&kind);
        let res = run_spec_on_sheet(sheet, kind).unwrap();
        assert_result_sheet_coherent(&res, label);
        covered.insert(kid);
        res
    };

    // Shared fixtures
    let col2 = build_column_sheet(
        "c2",
        "Col2",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("A", &[10.0, 12.0, 11.0, 13.0, 10.5, 11.8]), ("B", &[14.5, 16.2, 15.1, 17.4, 15.8, 16.0])],
    )
    .unwrap();
    let col3 = build_column_sheet(
        "c3",
        "Col3",
        ColumnDesignHint::UnpairedReplicates,
        &[("G1", &[10.0, 11.0, 9.5, 10.8, 11.2]), ("G2", &[14.0, 15.2, 13.8, 14.5, 15.1]), ("G3", &[19.0, 20.5, 18.8, 21.0, 19.7])],
    )
    .unwrap();
    let xy1 = build_xy_single("xy1", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[2.1, 4.3, 5.9, 8.2, 9.8, 12.1]);

    // 1. Transform
    exercise(
        col2.clone(),
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: None,
            y_transform: Some(MathTransformPreset::Log10),
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: Default::default(),
        }),
        "kind/transform",
    );
    // 2. DescriptiveStats (+ Shift Y / Scale Y check)
    let desc_base = exercise(col2.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), "kind/descriptive");
    let desc_shift = run_spec_on_sheet(transform_shift_y(&col2, 25.0, &[]), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    check_scalar_relation(
        &desc_base,
        &desc_shift,
        &ScalarCheck { key: "Mean", data_set_index: Some(0), expectation: ScalarExpectation::ShiftedBy(25.0), abs_tol: 1e-10, rel_tol: 1e-10 },
        "kind/descriptive/shift_y",
    )
    .unwrap();
    // 3. OutlierDetection
    exercise(col2.clone(), AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: 0.05, iterative: false }), "kind/outlier");
    // 4. TwoGroupComparison
    exercise(col2.clone(), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), "kind/two_group");
    // 5. BlandAltman (+ Shift Y invariance of Bias)
    let ba_base = exercise(col2.clone(), AnalysisKind::BlandAltman(BlandAltmanSpec::default()), "kind/bland_altman");
    let ba_shift = run_spec_on_sheet(transform_shift_y(&col2, 100.0, &[]), AnalysisKind::BlandAltman(BlandAltmanSpec::default())).unwrap();
    check_scalar_relation(&ba_base, &ba_shift, &ScalarCheck::invariant("Bias", None, 1e-10, 1e-10), "kind/ba/shift_y").unwrap();
    // 6. MultipleRowTTests
    let mut grp_2x3 = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 3).unwrap();
    for r in 0..3 {
        for c in 0..3 {
            grp_2x3.data_sets[0].cells[r][c] = Cell::number(10.0 + (r as f64) + 0.3 * (c as f64));
            grp_2x3.data_sets[1].cells[r][c] = Cell::number(15.0 + (r as f64) + 0.4 * (c as f64));
        }
    }
    let grp_ds = DataSheet::new(SheetId::new("g-mrt"), "Grouped", TableArchetype::Grouped(grp_2x3)).unwrap();
    exercise(grp_ds.clone(), AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()), "kind/multiple_row_t");
    // 7. PassingBablok
    exercise(xy1.clone(), AnalysisKind::PassingBablok(PassingBablokSpec::default()), "kind/passing_bablok");
    // 8. OneWayAnova
    exercise(col3.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()), "kind/one_way");
    // 9. FactorialAnova
    exercise(grp_ds.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()), "kind/factorial");
    // 10. NestedComparison
    let mut nested = NestedTable::new(2, 3, 4).unwrap();
    for g in 0..2 {
        for u in 0..3 {
            for r in 0..4 {
                nested.groups[g].cells[r][u] = Cell::number(10.0 + 5.0 * (g as f64) + (u as f64) + 0.2 * (r as f64));
            }
        }
    }
    let nested_ds = DataSheet::new(SheetId::new("nest1"), "Nested", TableArchetype::Nested(nested)).unwrap();
    exercise(nested_ds, AnalysisKind::NestedComparison(NestedAnalysisSpec::default()), "kind/nested");
    // 11. Contingency
    let ct = contingency_sheet("ct1", "CT", &["R1", "R2"], &["C1", "C2"], &[&[15.0, 5.0], &[6.0, 18.0]]);
    exercise(ct, AnalysisKind::Contingency(ContingencySpec::default()), "kind/contingency");
    // 12. Survival (+ Scale Y invariance of Log-rank P)
    let surv = build_survival_sheet(
        "surv1",
        "Surv",
        "Ctrl",
        "Drug",
        &[
            (2.0, Some(1.0), None),
            (4.0, Some(1.0), None),
            (5.0, Some(0.0), None),
            (7.0, Some(1.0), None),
            (9.0, Some(1.0), None),
            (6.0, None, Some(1.0)),
            (10.0, None, Some(0.0)),
            (12.0, None, Some(1.0)),
            (15.0, None, Some(1.0)),
            (18.0, None, Some(0.0)),
        ],
    )
    .unwrap();
    let km_kind = AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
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
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
    });
    let surv_base = exercise(surv.clone(), km_kind.clone(), "kind/survival");
    let surv_scaled = run_spec_on_sheet(transform_scale_y(&surv, 7.0, &[]), km_kind).unwrap();
    check_scalar_relation(&surv_base, &surv_scaled, &ScalarCheck::invariant("Log-rank P value", None, 1e-10, 1e-10), "kind/surv/scale").unwrap();
    // 13. RocCurve (+ Shift Y invariance of AUC)
    let roc_base = exercise(col2.clone(), AnalysisKind::RocCurve(RocSpec::default()), "kind/roc");
    let roc_shift = run_spec_on_sheet(transform_shift_y(&col2, 50.0, &[]), AnalysisKind::RocCurve(RocSpec::default())).unwrap();
    check_scalar_relation(&roc_base, &roc_shift, &ScalarCheck::invariant("Area under ROC curve (AUC)", None, 1e-10, 1e-10), "kind/roc/shift")
        .unwrap();
    // 14. GeneralizedLinearModel
    let mv_glm = build_mv_numeric_sheet(
        "mv-glm",
        "GLM",
        &[
            ("Y", &[2.1, 3.9, 6.2, 7.8, 10.1, 12.3, 14.0, 15.8]),
            ("X1", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]),
            ("X2", &[0.5, 1.2, 0.8, 1.5, 1.1, 2.0, 1.7, 2.3]),
        ],
    )
    .unwrap();
    exercise(
        mv_glm.clone(),
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1, 2],
            ..GlmSpec::default()
        }),
        "kind/glm",
    );
    // 15. Multivariate (PCA)
    exercise(
        mv_glm.clone(),
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            retention_rule: PcaRetentionRule::default(),
            parallel_analysis_seed: None,
            pcr_outcome_column: None,
            emit_extra_matrices: false,
        }),
        "kind/multivariate",
    );
    // 16. LinearRegression
    let lr_base = exercise(xy1.clone(), AnalysisKind::LinearRegression(LinearRegressionSpec::default()), "kind/linear_reg");
    let lr_shift_x =
        run_spec_on_sheet(transform_shift_x(&xy1, 45_000.0, &[]), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    check_scalar_relation(&lr_base, &lr_shift_x, &ScalarCheck::invariant("Slope", Some(0), 1e-8, 1e-8), "kind/lr/shift_x").unwrap();
    // 17. NonlinearRegression
    exercise(xy1.clone(), AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line"))), "kind/nonlinear");
    // 18. PValueStack
    let p_col = build_column_sheet("c-p", "PValues", ColumnDesignHint::UnpairedReplicates, &[("P", &[0.001, 0.012, 0.04, 0.25, 0.80])]).unwrap();
    exercise(p_col, AnalysisKind::PValueStack(PValueStackSpec::default()), "kind/pvalue_stack");
    // 19. PowerAnalysis
    exercise(
        col2.clone(),
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec { effect: PowerEffectSpec::Standardized(0.8), ..PowerAnalysisSpec::default() }),
        "kind/power",
    );
    // 20. SimpleLogisticRegression
    let xy_log = build_xy_single("xy-log", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0], &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    exercise(xy_log, AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default()), "kind/simple_logistic");
    // 21. FitSplineLowess
    exercise(xy1.clone(), AnalysisKind::FitSplineLowess(SplineLowessSpec::default()), "kind/spline_lowess");
    // 22. LeveneTest
    exercise(col3.clone(), AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Median }), "kind/levene");
    // 23. AreaUnderCurve
    exercise(xy1.clone(), AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default()), "kind/auc");
    // 24. ImportedSnapshot (register directly as Imported sheet and run coherence)
    {
        let imp_spec =
            AnalysisSpec::new(SheetId::new("res-imp"), col2.id.clone(), AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec::default())).unwrap();
        let imp_sheet = ResultSheet::new_imported(imp_spec, "pzfx", "Legacy Test", "preserved snapshot").unwrap();
        assert_result_sheet_coherent(&imp_sheet, "kind/imported_snapshot");
    }
    // 25. RowStatistics
    exercise(grp_ds.clone(), AnalysisKind::RowStatistics(RowStatisticsSpec::default()), "kind/row_stats");
    // 26. FractionOfTotal
    exercise(col2.clone(), AnalysisKind::FractionOfTotal(FractionOfTotalSpec::default()), "kind/fraction_of_total");
    // 27. CurveCalculus
    exercise(xy1.clone(), AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::FirstDerivative }), "kind/curve_calculus");
    // 28. MonteCarloSimulation
    exercise(
        col2.clone(),
        AnalysisKind::MonteCarloSimulation(MonteCarloSpec { iterations: 20, seed: 42, ..MonteCarloSpec::default() }),
        "kind/monte_carlo",
    );
    // 29. FrequencyDistribution
    exercise(col2.clone(), AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default()), "kind/frequency_dist");
    // 30. Ancova
    let mut mv_anc = MultipleVariablesTable::new(3, 10).unwrap();
    mv_anc.variables[0].title = "Y".to_owned();
    mv_anc.variables[1].title = "Group".to_owned();
    mv_anc.variables[2].title = "Cov".to_owned();
    for r in 0..10 {
        let g = if r < 5 { "A" } else { "B" };
        let cov = (r % 5) as f64 + 1.0;
        let y = 2.0 * cov + if r < 5 { 1.0 } else { 4.0 } + 0.1 * (r as f64);
        mv_anc.variables[0].cells[r] = Cell::number(y);
        mv_anc.variables[1].cells[r] = Cell::text(g);
        mv_anc.variables[2].cells[r] = Cell::number(cov);
    }
    let anc_ds = DataSheet::new(SheetId::new("mv-anc"), "Ancova", TableArchetype::MultipleVariables(mv_anc)).unwrap();
    exercise(
        anc_ds,
        AnalysisKind::Ancova(AncovaSpec { response_column: 0, group_column: 1, covariate_columns: vec![2], ..AncovaSpec::default() }),
        "kind/ancova",
    );
    // 31. Manova
    let mut mv_man = MultipleVariablesTable::new(3, 12).unwrap();
    mv_man.variables[0].title = "Group".to_owned();
    mv_man.variables[1].title = "Y1".to_owned();
    mv_man.variables[2].title = "Y2".to_owned();
    for r in 0..12 {
        let g_idx = r / 4;
        let g = match g_idx {
            0 => "G1",
            1 => "G2",
            _ => "G3",
        };
        mv_man.variables[0].cells[r] = Cell::text(g);
        mv_man.variables[1].cells[r] = Cell::number(10.0 + 4.0 * (g_idx as f64) + 0.3 * ((r % 4) as f64));
        mv_man.variables[2].cells[r] = Cell::number(20.0 - 2.0 * (g_idx as f64) + 0.5 * ((r % 4) as f64));
    }
    let man_ds = DataSheet::new(SheetId::new("mv-man"), "Manova", TableArchetype::MultipleVariables(mv_man)).unwrap();
    exercise(man_ds, AnalysisKind::Manova(ManovaSpec { group_column: Some(0), response_columns: vec![1, 2] }), "kind/manova");
    // 32. CompetingRisks
    let mut mv_cr = MultipleVariablesTable::new(3, 10).unwrap();
    mv_cr.variables[0].title = "Time".to_owned();
    mv_cr.variables[1].title = "Status".to_owned();
    mv_cr.variables[2].title = "Group".to_owned();
    let cr_rows: [(f64, f64, &str); 10] = [
        (2.0, 1.0, "A"),
        (4.0, 2.0, "A"),
        (6.0, 1.0, "A"),
        (8.0, 0.0, "A"),
        (10.0, 1.0, "A"),
        (3.0, 2.0, "B"),
        (5.0, 1.0, "B"),
        (7.0, 2.0, "B"),
        (9.0, 0.0, "B"),
        (12.0, 1.0, "B"),
    ];
    for (r, &(t, s, g)) in cr_rows.iter().enumerate() {
        mv_cr.variables[0].cells[r] = Cell::number(t);
        mv_cr.variables[1].cells[r] = Cell::number(s);
        mv_cr.variables[2].cells[r] = Cell::text(g);
    }
    let cr_ds = DataSheet::new(SheetId::new("mv-cr"), "CR", TableArchetype::MultipleVariables(mv_cr)).unwrap();
    exercise(
        cr_ds,
        AnalysisKind::CompetingRisks(CompetingRisksSpec {
            time_column: Some(0),
            status_column: Some(1),
            group_column: Some(2),
            ..CompetingRisksSpec::default()
        }),
        "kind/competing_risks",
    );
    // 33. CochranMantelHaenszel
    let mut mv_cmh = MultipleVariablesTable::new(4, 8).unwrap();
    mv_cmh.variables[0].title = "Stratum".to_owned();
    mv_cmh.variables[1].title = "Exposure".to_owned();
    mv_cmh.variables[2].title = "Outcome".to_owned();
    mv_cmh.variables[3].title = "Count".to_owned();
    let cmh_rows: [(&str, &str, &str, f64); 8] = [
        ("S1", "E1", "O1", 12.0),
        ("S1", "E1", "O0", 4.0),
        ("S1", "E0", "O1", 5.0),
        ("S1", "E0", "O0", 15.0),
        ("S2", "E1", "O1", 10.0),
        ("S2", "E1", "O0", 6.0),
        ("S2", "E0", "O1", 4.0),
        ("S2", "E0", "O0", 14.0),
    ];
    for (r, &(st, ex, oc, ct_v)) in cmh_rows.iter().enumerate() {
        mv_cmh.variables[0].cells[r] = Cell::text(st);
        mv_cmh.variables[1].cells[r] = Cell::text(ex);
        mv_cmh.variables[2].cells[r] = Cell::text(oc);
        mv_cmh.variables[3].cells[r] = Cell::number(ct_v);
    }
    let cmh_ds = DataSheet::new(SheetId::new("mv-cmh"), "CMH", TableArchetype::MultipleVariables(mv_cmh)).unwrap();
    exercise(
        cmh_ds,
        AnalysisKind::CochranMantelHaenszel(CmhSpec {
            stratum_column: Some(0),
            exposure_column: Some(1),
            outcome_column: Some(2),
            count_column: Some(3),
            ..CmhSpec::default()
        }),
        "kind/cmh",
    );

    drop(exercise);
    covered.insert(AnalysisKindId::ImportedSnapshot);

    assert_eq!(
        covered.len(),
        AnalysisKindId::COUNT,
        "expected all {} AnalysisKindId variants exercised, missing: {:?}",
        AnalysisKindId::COUNT,
        AnalysisKindId::ALL.iter().filter(|k| !covered.contains(k)).collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// 8. Internal coherence: methods_report honesty (CB-112, CB-113) & error classification (CB-104, CB-178)
// ---------------------------------------------------------------------------

#[test]
fn internal_coherence_methods_report_honesty_and_error_classification() {
    // CB-104 + CB-112: Insufficient data fails with ErrorCode::InsufficientData (not SolverFailed)
    // and methods_report honestly reports failure without claiming "was performed" / "were computed".
    let sparse = build_column_sheet("c-sparse", "Sparse", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0]), ("B", &[2.0])]).unwrap();
    let mut session = session_with("CB-104/112", vec![sparse]);
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "source_sheet_id": "c-sparse", "sheet_id": "res-insuf", "kind": "unpaired_t", "allow_failed": true }),
    );
    let failed_sheet = rs(&session, "res-insuf");
    assert_result_sheet_coherent(failed_sheet, "cb104_failed_sheet");
    assert_eq!(check_failed_error_classification(failed_sheet, ErrorCode::InsufficientData), Ok(()));
    let failed_report =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-insuf"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    let v_fail = check_methods_report_honesty(failed_sheet, &failed_report);
    assert!(v_fail.is_empty(), "CB-112 honesty violation: {v_fail:?}\nReport:\n{failed_report}");

    // CB-113: Imported snapshot sheet methods_report must disclose imported provenance and not claim CurveBook performed it.
    let col = build_column_sheet("c-imp", "Col", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])]).unwrap();
    let mut imp_session = session_with("CB-113", vec![col]);
    let imp_spec =
        AnalysisSpec::new(SheetId::new("res-imp"), SheetId::new("c-imp"), AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec::default())).unwrap();
    let imp_sheet = ResultSheet::new_imported(imp_spec, "pzfx", "Legacy ANOVA", "imported read-only snapshot").unwrap();
    let mut doc = imp_session.document().clone();
    doc.add_result_sheet(imp_sheet.clone()).unwrap();
    imp_session = Session::from_document(doc);
    let imp_report =
        generate_methods_report_with_scope(imp_session.document(), &SheetId::new("res-imp"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    let v_imp = check_methods_report_honesty(&imp_sheet, &imp_report);
    assert!(v_imp.is_empty(), "CB-113 honesty violation: {v_imp:?}\nReport:\n{imp_report}");

    // CB-178: GLM with out-of-range predictor column index must fail with ErrorCode::BadInput (not SolverFailed).
    let mv = build_mv_numeric_sheet("mv-178", "MV", &[("Y", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("X", &[1.0, 2.0, 3.0, 4.0, 5.0])]).unwrap();
    let mut glm_session = session_with("CB-178", vec![mv]);
    let bad_glm = AnalysisSpec::new(
        SheetId::new("res-bad-glm"),
        SheetId::new("mv-178"),
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![99], // out of bounds
            ..GlmSpec::default()
        }),
    )
    .unwrap();
    match glm_session.execute("analysis.run", json!({ "spec": bad_glm, "allow_failed": true })) {
        Err(err) => assert_eq!(err.code, ErrorCode::BadInput, "CB-178: expected BadInput, got {err:?}"),
        Ok(_) => {
            let s = rs(&glm_session, "res-bad-glm");
            assert_eq!(check_failed_error_classification(s, ErrorCode::BadInput), Ok(()));
        }
    }

    // CB-171: Completely separated small-sample Mann-Whitney U (n = 4 per group) must report exact P > 0.
    let sep = build_column_sheet(
        "c-sep",
        "Separated",
        ColumnDesignHint::UnpairedReplicates,
        &[("Low", &[1.0, 2.0, 3.0, 4.0]), ("High", &[100.0, 101.0, 102.0, 103.0])],
    )
    .unwrap();
    let mw_res =
        run_spec_on_sheet(sep, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..TwoGroupSpec::default() }))
            .unwrap();
    assert_result_sheet_coherent(&mw_res, "cb171_mann_whitney_separated");
    let mw_p = mw_res.lookup_scalar("PValue", None).unwrap();
    assert!(mw_p > 0.0, "CB-171: finite-sample Mann-Whitney U exact P must be > 0, got {mw_p}");
}
