//! Independent D1 oracles for normalization, baseline removal, and mathematical transform
//! uncertainty propagation (`crates/transform/src/ops/`).
//!
//! Reference provenance:
//! - Exact rational arithmetic (`fractions.Fraction`) for affine normalization and linear
//!   windowed/row-wise baseline removal.
//! - High-precision nonlinear evaluations and analytical derivatives (`JCGM 100:2008` / GUM §5.1.2)
//!   via `mpmath 1.4.1` at 80 and 120 decimal digits (agreeing within `7.05e-80`), corroborated
//!   with `R 4.5.2` to full IEEE-754 binary64 precision.
//! - Reproduce all stored reference constants with `reference/normalization.py`.
//!
//! Tolerance justification:
//! - `LINEAR_TOL = 1e-12`: bounds IEEE-754 binary64 rounding across small affine rescalings,
//!   compensated means, and row-index linear interpolations.
//! - `NONLINEAR_ABS_TOL = 1e-12`, `NONLINEAR_REL_TOL = 1e-12`: bounds libm elementary function
//!   rounding (`ln`, `log10`, `asin`, `sqrt`) and `norm_ppf` / `norm_pdf` probit evaluation against
//!   120-digit `mpmath` constants rounded once to binary64.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineOperation, Cell, CellValue, DataSheet, ErrorPropagationMode, HookSource, MathTransformPreset,
    NormalizeAnchor, ResultCell, ResultStatus, ResultTabKind, SheetId, SubcolumnMode, TransformAnalysisSpec,
};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;
use curvebook_transform::{
    BaselineKind, MathTransformOp, TransformContext, TransformError, execute_analysis_transform, execute_math_op, execute_math_transform,
    execute_normalize, execute_remove_baseline, execute_remove_baseline_kind, execute_transform,
};

use crate::common::{
    SubExp::{Empty, Num},
    Xy3Col, as_col, as_grouped, as_xy, assert_cells_3, assert_col_vals, assert_scalar_anchor, col_sheet, empty, excl, grouped_sheet,
    info_with_numbers, num, xy_3sub, xy_3sub_clean,
};

const LINEAR_TOL: f64 = 1e-12;
const NORMALIZATION_ORACLES: &str = include_str!("../oracles/normalization.json");

fn load_normalization_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/transform/tests/oracles/normalization.json", NORMALIZATION_ORACLES).unwrap()
}

fn col_opt_vals_checked(sheet: &DataSheet, col: usize, excl_rows: &[usize], label: &str) -> Vec<Option<f64>> {
    let tbl = as_col(sheet);
    tbl.data_sets[col]
        .cells
        .iter()
        .enumerate()
        .map(|(r, row)| {
            let cell = &row[0];
            assert_eq!(cell.excluded, excl_rows.contains(&r), "{label} col {col} row {r} excluded mismatch");
            match cell.value {
                CellValue::Empty => None,
                _ => Some(cell.value.finite_f64().unwrap_or_else(|| panic!("{label} c{col} r{r}: {cell:?}"))),
            }
        })
        .collect()
}

fn cells_3_opt_vals(cells: &[Cell]) -> Vec<Option<f64>> {
    cells
        .iter()
        .take(3)
        .map(|c| match c.value {
            CellValue::Empty => None,
            _ => Some(c.active_number().unwrap_or_else(|| panic!("expected active number, got {c:?}"))),
        })
        .collect()
}

fn find_scalar_anchor(scalars: &[curvebook_doc::ResultScalarEntry], key: &str, ds_idx: Option<usize>, label: &str) -> f64 {
    let entry = scalars.iter().find(|s| s.key == key && s.data_set_index == ds_idx).unwrap_or_else(|| panic!("{label}: missing ({key}, {ds_idx:?})"));
    assert_eq!(entry.units, None, "{label}: scalar {key} units");
    entry.value
}

#[test]
fn normalization_per_dataset_and_pooled_fraction_and_percent_match_rationals() {
    let cf = load_normalization_oracles();
    // Unequal dataset ranges with excluded extremes (500* high in Ctrl, -200* low in Drug) and blank row 3.
    let s = col_sheet(
        "norm-src",
        &[
            ("Ctrl", &[num(10.0), num(30.0), num(50.0), empty(), num(90.0), excl(500.0)]),
            ("Drug", &[excl(-200.0), num(30.0), num(70.0), empty(), num(110.0), num(190.0)]),
        ],
    );
    let ctx = TransformContext::default();

    for (case_id, pct, per_ds) in
        [("normalize_per_dataset_fraction", false, true), ("normalize_per_dataset_percent", true, true), ("normalize_pooled_fraction", false, false)]
    {
        let out = if pct {
            let spec = TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::ColumnMin,
                hundred_anchor: NormalizeAnchor::ColumnMax,
                output_percent: true,
                per_data_set: per_ds,
            };
            execute_transform(&s, &spec, &ctx).unwrap()
        } else {
            execute_normalize(&s, &NormalizeAnchor::ColumnMin, &NormalizeAnchor::ColumnMax, false, per_ds, &ctx).unwrap()
        };
        if per_ds {
            assert_eq!(out.scalars.len(), 4, "{case_id}");
            cf.assert_case(
                case_id,
                &[
                    ("ctrl_zero_anchor", find_scalar_anchor(&out.scalars, "ZeroAnchor", Some(0), case_id).into()),
                    ("ctrl_hundred_anchor", find_scalar_anchor(&out.scalars, "HundredAnchor", Some(0), case_id).into()),
                    ("drug_zero_anchor", find_scalar_anchor(&out.scalars, "ZeroAnchor", Some(1), case_id).into()),
                    ("drug_hundred_anchor", find_scalar_anchor(&out.scalars, "HundredAnchor", Some(1), case_id).into()),
                    ("col0", col_opt_vals_checked(&out.data_sheet, 0, &[5], case_id).into()),
                    ("col1", col_opt_vals_checked(&out.data_sheet, 1, &[0], case_id).into()),
                ],
            );
        } else {
            assert_eq!(out.scalars.len(), 2, "{case_id}");
            cf.assert_case(
                case_id,
                &[
                    ("pooled_zero_anchor", find_scalar_anchor(&out.scalars, "ZeroAnchor", None, case_id).into()),
                    ("pooled_hundred_anchor", find_scalar_anchor(&out.scalars, "HundredAnchor", None, case_id).into()),
                    ("col0", col_opt_vals_checked(&out.data_sheet, 0, &[5], case_id).into()),
                    ("col1", col_opt_vals_checked(&out.data_sheet, 1, &[0], case_id).into()),
                ],
            );
        }
    }

    // 1d. Pooled percentage via typed AnalysisSpec -> ResultSheet (AC #4).
    let norm_spec = TransformAnalysisSpec::Normalize {
        zero_anchor: NormalizeAnchor::ColumnMin,
        hundred_anchor: NormalizeAnchor::ColumnMax,
        output_percent: true,
        per_data_set: false,
    };
    let analysis = AnalysisSpec::new("an-norm-pooled", "norm-src", AnalysisKind::Transform(norm_spec)).unwrap();
    let res = execute_analysis_transform(&s, &analysis, &ctx).unwrap();
    assert_eq!(res.status, ResultStatus::UpToDate);
    assert_eq!((res.title(), res.tabs.len(), res.tabs[0].kind), ("Normalize", 1, ResultTabKind::MainSummary));
    cf.assert_assertion("normalize_pooled_percent", "pooled_zero_anchor", res.lookup_scalar("zeroanchor", None).unwrap());
    assert_eq!(
        res.tabs[0].rows[0..3],
        [vec![ResultCell::Boolean(false)], vec![ResultCell::Boolean(true)], vec![ResultCell::Number { value: 2.0, prefix: None, units: None }]]
    );

    let norm_data = res.analyzable_data.as_ref().unwrap();
    cf.assert_case(
        "normalize_pooled_percent",
        &[
            ("pooled_zero_anchor", res.lookup_scalar("ZeroAnchor", None).unwrap().into()),
            ("pooled_hundred_anchor", res.lookup_scalar("HundredAnchor", None).unwrap().into()),
            ("col0", col_opt_vals_checked(norm_data, 0, &[5], "pool_pct_result").into()),
            ("col1", col_opt_vals_checked(norm_data, 1, &[0], "pool_pct_result").into()),
        ],
    );
}

#[test]
fn normalization_coincident_anchors_return_invalid_spec_and_hooked_summary_scales() {
    let ctx = TransformContext::default();
    let const_col = col_sheet(
        "norm-coincident",
        &[("Varying", &[num(1.0), num(5.0), empty(), num(9.0)]), ("Constant", &[num(25.0), num(25.0), empty(), excl(99.0)])],
    );
    let all_const = col_sheet("norm-all-const", &[("A", &[num(12.5), excl(-50.0)]), ("B", &[num(12.5), empty()])]);
    for (label, s, z, h, pct, per) in [
        ("per-dataset coincident", &const_col, NormalizeAnchor::ColumnMin, NormalizeAnchor::ColumnMax, true, true),
        ("pooled coincident", &all_const, NormalizeAnchor::ColumnMin, NormalizeAnchor::ColumnMax, false, false),
        ("fixed coincident", &const_col, NormalizeAnchor::FixedValue(7.5), NormalizeAnchor::FixedValue(7.5), true, false),
    ] {
        assert!(matches!(execute_normalize(s, &z, &h, pct, per, &ctx), Err(TransformError::InvalidSpec { .. })), "{label}");
    }

    // ControlColumnMean (col 0 active mean = 20.0) + Hooked InfoConstant (100.0) on MeanSemN.
    let info = info_with_numbers("info-norm", &[("MaxPlateau", 100.0)]);
    let hook_ctx = TransformContext { info_sheet: Some(&info), selected_data_sets: vec![1], ..TransformContext::default() };
    let xy_sem = xy_3sub_clean(
        "xy-norm-sem",
        SubcolumnMode::MeanSemN,
        &[1.0, 2.0, 3.0],
        &[
            ("Ctrl", &[[Some(10.0), Some(1.0), Some(3.0)], [Some(20.0), Some(1.0), Some(3.0)], [Some(30.0), Some(1.0), Some(3.0)]]),
            ("Trt", &[[Some(40.0), Some(4.0), Some(5.0)], [Some(60.0), Some(8.0), Some(5.0)], [Some(100.0), Some(4.0), Some(5.0)]]),
        ],
    );
    let hook = NormalizeAnchor::Hooked(HookSource::InfoConstant {
        info_sheet_id: Some(SheetId::new("info-norm")),
        constant_name: String::from("MaxPlateau"),
    });
    let sem_norm = execute_normalize(&xy_sem, &NormalizeAnchor::ControlColumnMean { column: 0 }, &hook, true, true, &hook_ctx).unwrap();
    assert_scalar_anchor(&sem_norm.scalars, "ZeroAnchor", Some(1), 20.0, LINEAR_TOL, "MeanSemN hooked");
    assert_scalar_anchor(&sem_norm.scalars, "HundredAnchor", Some(1), 100.0, LINEAR_TOL, "MeanSemN hooked");
    let sem_xy = as_xy(&sem_norm.data_sheet);
    assert_cells_3(&sem_xy.data_sets[0].cells[0], [Num(10.0), Num(1.0), Num(3.0)], (LINEAR_TOL, 0.0), "unselected Ctrl r0");
    for (r, exp) in [(0, [Num(25.0), Num(5.0), Num(5.0)]), (1, [Num(50.0), Num(10.0), Num(5.0)]), (2, [Num(100.0), Num(5.0), Num(5.0)])] {
        assert_cells_3(&sem_xy.data_sets[1].cells[r], exp, (LINEAR_TOL, 0.0), &format!("MeanSemN r{r}"));
    }

    // Decreasing normalization (ZeroAnchor = 100 > HundredAnchor = 20) reverses MeanLowHigh & UpperLowerLimits.
    let xy_lh = xy_3sub_clean("xy-norm-lh", SubcolumnMode::MeanLowHigh, &[1.0], &[("Series", &[[Some(40.0), Some(4.0), Some(12.0)]])]);
    let dec_lh = execute_normalize(&xy_lh, &NormalizeAnchor::FixedValue(100.0), &NormalizeAnchor::FixedValue(20.0), true, true, &ctx).unwrap();
    assert_cells_3(&as_xy(&dec_lh.data_sheet).data_sets[0].cells[0], [Num(75.0), Num(15.0), Num(5.0)], (LINEAR_TOL, 0.0), "dec MeanLowHigh");

    let xy_ul = xy_3sub_clean(
        "xy-norm-ul",
        SubcolumnMode::UpperLowerLimits,
        &[1.0, 2.0],
        &[("Limits", &[[Some(40.0), Some(36.0), Some(52.0)], [Some(40.0), Some(36.0), None]])],
    );
    let dec_ul = execute_normalize(&xy_ul, &NormalizeAnchor::FixedValue(100.0), &NormalizeAnchor::FixedValue(20.0), true, true, &ctx).unwrap();
    let ul_xy = as_xy(&dec_ul.data_sheet);
    assert_cells_3(&ul_xy.data_sets[0].cells[0], [Num(75.0), Num(60.0), Num(80.0)], (LINEAR_TOL, 0.0), "dec UL r0");
    assert_cells_3(&ul_xy.data_sets[0].cells[1], [Num(75.0), Empty, Num(80.0)], (LINEAR_TOL, 0.0), "dec UL r1");
}

#[test]
fn baseline_first_and_last_linear_windows_zero_denominator_and_missing_anchor() {
    let cf = load_normalization_oracles();
    let s = col_sheet(
        "base-lin",
        &[
            ("ExcludedTrailingCentroid", &[num(-4.0), num(-2.0), num(5.0), num(8.0), empty(), num(6.0), excl(100.0), num(9.0), num(12.0)]),
            ("MissingInWindow", &[num(1.0), empty(), num(4.0), num(7.0), num(10.0), num(7.0), num(9.0), num(13.0), num(15.0)]),
            ("EmptyLeadingWindow", &[empty(), excl(50.0), num(10.0), num(20.0), empty(), num(30.0), num(40.0), num(50.0), num(60.0)]),
            ("LinearZeroCrossingCentroid", &[num(-4.0), num(-2.0), num(5.0), num(8.0), empty(), num(6.0), excl(100.0), num(10.0), num(12.0)]),
        ],
    );
    let col2_empty = [None; 9];

    let ctx = TransformContext::default();
    let kind = BaselineKind::FirstAndLastLinear { first_k: 2, last_k: 4 };
    for (case_id, op, warn_count, zero_warn, check_col2) in [
        ("baseline_first_last_linear_difference", BaselineOperation::Difference, 6, false, true),
        ("baseline_first_last_linear_ratio", BaselineOperation::Ratio, 7, true, true),
        ("baseline_first_last_linear_percent_change", BaselineOperation::PercentChange, 7, true, false),
        ("baseline_first_last_linear_fractional_change", BaselineOperation::FractionalChange, 7, true, false),
    ] {
        let out = execute_remove_baseline_kind(&s, &kind, op, &ctx).unwrap();
        assert_eq!(out.warnings.len(), warn_count, "{case_id}: {:?}", out.warnings);
        if zero_warn {
            assert!(
                out.warnings.iter().any(|w| w.contains("row 3 of \"LinearZeroCrossingCentroid\"") && w.contains("baseline=0")),
                "{case_id}: {:?}",
                out.warnings
            );
        } else {
            assert!(
                out.warnings.iter().all(|w| w.contains("\"EmptyLeadingWindow\"") && w.contains("missing baseline")),
                "{case_id}: {:?}",
                out.warnings
            );
        }
        cf.assert_case(
            case_id,
            &[
                ("col0", col_opt_vals_checked(&out.data_sheet, 0, &[6], case_id).into()),
                ("col1", col_opt_vals_checked(&out.data_sheet, 1, &[], case_id).into()),
                ("col3", col_opt_vals_checked(&out.data_sheet, 3, &[6], case_id).into()),
            ],
        );
        if check_col2 {
            assert_col_vals(&out.data_sheet, 2, &col2_empty, &[1], LINEAR_TOL, case_id);
        }
    }
}

#[test]
fn baseline_columns_rowwise_preserves_sem_handles_zero_missing_excluded_and_negative() {
    let s = xy_3sub(
        "xy-rowwise-base",
        SubcolumnMode::MeanSemN,
        &[1.0, 2.0, 3.0, 4.0, 5.0],
        &[
            Xy3Col {
                title: "Baseline",
                triples: &[
                    [Some(4.0), Some(0.2), Some(4.0)],
                    [Some(0.0), Some(0.1), Some(4.0)],
                    [None, None, None],
                    [Some(10.0), Some(0.5), Some(4.0)],
                    [Some(-2.0), Some(0.25), Some(4.0)],
                ],
                excl_primary: &[false, false, false, true, false],
            },
            Xy3Col {
                title: "Treated",
                triples: &[
                    [Some(10.0), Some(0.8), Some(6.0)],
                    [Some(5.0), Some(0.5), Some(6.0)],
                    [Some(12.0), Some(0.6), Some(6.0)],
                    [Some(20.0), Some(1.0), Some(6.0)],
                    [Some(7.0), Some(0.5), Some(6.0)],
                ],
                excl_primary: &[false; 5],
            },
        ],
    );
    let ctx = TransformContext { selected_data_sets: vec![1], ..TransformContext::default() };
    let lin = (LINEAR_TOL, 0.0);

    let diff_out = execute_remove_baseline(&s, &[0], BaselineOperation::Difference, &ctx).unwrap();
    assert_eq!(diff_out.warnings.len(), 4, "missing/excluded baseline rows 2 and 3 blank Mean+SEM: {:?}", diff_out.warnings);
    let d_xy = as_xy(&diff_out.data_sheet);
    for (r, exp) in [
        (0, [Num(6.0), Num(0.8), Num(6.0)]),
        (1, [Num(5.0), Num(0.5), Num(6.0)]),
        (2, [Empty, Empty, Num(6.0)]),
        (3, [Empty, Empty, Num(6.0)]),
        (4, [Num(9.0), Num(0.5), Num(6.0)]),
    ] {
        assert_cells_3(&d_xy.data_sets[1].cells[r], exp, lin, &format!("diff r{r}"));
    }

    for (op, r0, r4) in [
        (BaselineOperation::Ratio, [Num(2.5), Num(0.2), Num(6.0)], [Num(-3.5), Num(0.25), Num(6.0)]),
        (BaselineOperation::PercentChange, [Num(150.0), Num(20.0), Num(6.0)], [Num(-450.0), Num(25.0), Num(6.0)]),
        (BaselineOperation::FractionalChange, [Num(1.5), Num(0.2), Num(6.0)], [Num(-4.5), Num(0.25), Num(6.0)]),
    ] {
        let out = execute_remove_baseline(&s, &[0], op, &ctx).unwrap();
        assert_eq!(out.warnings.len(), 6, "{op:?} warnings: {:?}", out.warnings);
        let xy = as_xy(&out.data_sheet);
        assert_cells_3(&xy.data_sets[1].cells[0], r0, lin, &format!("{op:?} r0"));
        assert_cells_3(&xy.data_sets[1].cells[4], r4, lin, &format!("{op:?} r4"));
        for r in [1_usize, 2, 3] {
            assert_cells_3(&xy.data_sets[1].cells[r], [Empty, Empty, Num(6.0)], lin, &format!("{op:?} r{r}"));
        }
    }

    // Negative baseline Ratio / PercentChange / FractionalChange on MeanLowHigh swap -Error/+Error; Difference does not.
    let lh_s = xy_3sub_clean(
        "xy-base-lh",
        SubcolumnMode::MeanLowHigh,
        &[1.0],
        &[("Base", &[[Some(-2.0), Some(0.0), Some(0.0)]]), ("Trt", &[[Some(8.0), Some(1.0), Some(3.0)]])],
    );
    for (op, exp) in [
        (BaselineOperation::Difference, [Num(10.0), Num(1.0), Num(3.0)]),
        (BaselineOperation::Ratio, [Num(-4.0), Num(1.5), Num(0.5)]),
        (BaselineOperation::PercentChange, [Num(-500.0), Num(150.0), Num(50.0)]),
        (BaselineOperation::FractionalChange, [Num(-5.0), Num(1.5), Num(0.5)]),
    ] {
        let out = execute_remove_baseline(&lh_s, &[0], op, &ctx).unwrap();
        assert_cells_3(&as_xy(&out.data_sheet).data_sets[1].cells[0], exp, lin, &format!("lh {op:?}"));
    }

    // Typed AnalysisSpec -> ResultSheet for RemoveBaseline (AC #4).
    let base_spec = TransformAnalysisSpec::RemoveBaseline {
        baseline_columns: vec![0],
        operation: BaselineOperation::Ratio,
        baseline_kind: None,
        retain_unselected_columns: true,
    };
    let base_analysis = AnalysisSpec::new("an-base-ratio", "xy-rowwise-base", AnalysisKind::Transform(base_spec)).unwrap();
    let base_res = execute_analysis_transform(&s, &base_analysis, &ctx).unwrap();
    assert_eq!(base_res.status, ResultStatus::UpToDate);
    assert_eq!(base_res.title(), "Remove baseline");
    let base_xy = as_xy(base_res.analyzable_data.as_ref().unwrap());
    assert_cells_3(&base_xy.data_sets[1].cells[0], [Num(2.5), Num(0.2), Num(6.0)], lin, "ResultSheet baseline r0");
    assert_eq!(base_xy.data_sets[1].cells[1][0].value, CellValue::Empty);
}

#[test]
fn math_transform_uncertainty_propagation_delta_and_endpoints_match_mpmath() {
    let cf = load_normalization_oracles();
    let ctx = TransformContext::default();
    let pos_s = xy_3sub(
        "xy-math-pos",
        SubcolumnMode::MeanSemN,
        &[1.0, 2.0, 3.0, 4.0],
        &[Xy3Col {
            title: "Conc",
            triples: &[
                [Some(2.5), Some(0.35), Some(6.0)],
                [Some(0.5), Some(0.75), Some(5.0)],
                [Some(-0.5), Some(0.2), Some(4.0)],
                [Some(-1.0), Some(0.2), Some(4.0)],
            ],
            excl_primary: &[false, false, false, true],
        }],
    );

    // 3a. Ln with FirstOrderDeltaMethod vs ReplicateEndpoints (including OOD behavior).
    let ln_delta = execute_math_op(&pos_s, &MathTransformOp::Ln, ErrorPropagationMode::FirstOrderDeltaMethod, &ctx).unwrap();
    assert_eq!(ln_delta.warnings.len(), 1, "{:?}", ln_delta.warnings);
    assert!(ln_delta.warnings[0].contains("row 3 of \"Conc\"") && ln_delta.warnings[0].contains("outside transform domain"));
    let ld_xy = as_xy(&ln_delta.data_sheet);
    cf.assert_assertion("math_uncertainty_ln_and_presets_mpmath", "ln_delta_r0", cells_3_opt_vals(&ld_xy.data_sets[0].cells[0]));
    cf.assert_assertion("math_uncertainty_ln_and_presets_mpmath", "ln_delta_r1", cells_3_opt_vals(&ld_xy.data_sets[0].cells[1]));
    assert_cells_3(&ld_xy.data_sets[0].cells[2], [Empty, Empty, Num(4.0)], (LINEAR_TOL, 0.0), "ln delta r2");
    assert!(ld_xy.data_sets[0].cells[3][0].excluded && ld_xy.data_sets[0].cells[3][0].value == CellValue::Empty);
    assert_eq!(ld_xy.data_sets[0].cells[3][1].value, CellValue::Empty);

    let ln_ep = execute_math_op(&pos_s, &MathTransformOp::Ln, ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
    assert_eq!(ln_ep.warnings.len(), 2);
    assert!(ln_ep.warnings[0].contains("spread blanked"));
    let le_xy = as_xy(&ln_ep.data_sheet);
    cf.assert_assertion("math_uncertainty_ln_and_presets_mpmath", "ln_ep_r0", cells_3_opt_vals(&le_xy.data_sets[0].cells[0]));
    cf.assert_assertion("math_uncertainty_ln_and_presets_mpmath", "ln_ep_r1", cells_3_opt_vals(&le_xy.data_sets[0].cells[1]));

    // 3b. Increasing & decreasing presets on MeanSdN row (2.5, 0.35, N=6).
    let clean_sd = xy_3sub_clean("xy-math-sd", SubcolumnMode::MeanSdN, &[2.5], &[("Series", &[[Some(2.5), Some(0.35), Some(6.0)]])]);
    for (preset, delta_name, ep_name) in [
        (MathTransformPreset::Log10, "log10_delta", "log10_ep"),
        (MathTransformPreset::Reciprocal, "reciprocal_delta", "reciprocal_ep"),
        (MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 }, "neg_log_m_delta", "neg_log_m_ep"),
    ] {
        let op = MathTransformOp::Preset(preset);
        let d_out = execute_math_transform(&clean_sd, None, Some(&op), ErrorPropagationMode::FirstOrderDeltaMethod, &ctx).unwrap();
        let e_out = execute_math_transform(&clean_sd, None, Some(&op), ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
        assert!(d_out.warnings.is_empty() && e_out.warnings.is_empty(), "{delta_name}");
        cf.assert_assertion("math_uncertainty_ln_and_presets_mpmath", delta_name, cells_3_opt_vals(&as_xy(&d_out.data_sheet).data_sets[0].cells[0]));
        cf.assert_assertion("math_uncertainty_ln_and_presets_mpmath", ep_name, cells_3_opt_vals(&as_xy(&e_out.data_sheet).data_sets[0].cells[0]));
    }

    // MeanCvN (Mean=2.5, %CV=14.0 -> SD=0.35, N=6) under decreasing Reciprocal.
    let clean_cv = xy_3sub_clean("xy-math-cv", SubcolumnMode::MeanCvN, &[2.5], &[("Series", &[[Some(2.5), Some(14.0), Some(6.0)]])]);
    let cv_d = execute_math_op(&clean_cv, &MathTransformOp::Reciprocal, ErrorPropagationMode::FirstOrderDeltaMethod, &ctx).unwrap();
    let cv_e = execute_math_op(&clean_cv, &MathTransformOp::Reciprocal, ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
    cf.assert_assertion(
        "math_uncertainty_ln_and_presets_mpmath",
        "cv_reciprocal_delta",
        cells_3_opt_vals(&as_xy(&cv_d.data_sheet).data_sets[0].cells[0]),
    );
    cf.assert_assertion(
        "math_uncertainty_ln_and_presets_mpmath",
        "cv_reciprocal_ep",
        cells_3_opt_vals(&as_xy(&cv_e.data_sheet).data_sets[0].cells[0]),
    );
}

#[test]
fn math_transform_proportion_uncertainty_and_result_sheet() {
    let cf = load_normalization_oracles();
    let ctx = TransformContext::default();
    let prop_s = xy_3sub_clean(
        "xy-math-prop",
        SubcolumnMode::MeanSemN,
        &[1.0, 2.0],
        &[("Prop", &[[Some(0.25), Some(0.08), Some(9.0)], [Some(1.0), Some(0.05), Some(4.0)]])],
    );

    for (preset, delta_name, ep_name, p1_is_ood) in [
        (MathTransformPreset::Logit, "logit_delta_r0", "logit_ep_r0", true),
        (MathTransformPreset::Probit, "probit_delta_r0", "probit_ep_r0", true),
        (MathTransformPreset::ArcsinSqrt, "arcsin_sqrt_delta_r0", "arcsin_sqrt_ep_r0", false),
    ] {
        let d_spec = TransformAnalysisSpec::Math {
            x_transform: Some(MathTransformPreset::Log10),
            y_transform: Some(preset),
            error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: Default::default(),
        };
        let e_spec = TransformAnalysisSpec::Math {
            x_transform: None,
            y_transform: Some(preset),
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: Default::default(),
        };
        let (d_out, e_out) = (execute_transform(&prop_s, &d_spec, &ctx).unwrap(), execute_transform(&prop_s, &e_spec, &ctx).unwrap());
        let (d_xy, e_xy) = (as_xy(&d_out.data_sheet), as_xy(&e_out.data_sheet));
        cf.assert_assertion("math_uncertainty_proportions_mpmath", "x0_log10", d_xy.x_value_at(0).unwrap());
        cf.assert_assertion("math_uncertainty_proportions_mpmath", "x1_log10", d_xy.x_value_at(1).unwrap());
        cf.assert_assertion("math_uncertainty_proportions_mpmath", delta_name, cells_3_opt_vals(&d_xy.data_sets[0].cells[0]));
        cf.assert_assertion("math_uncertainty_proportions_mpmath", ep_name, cells_3_opt_vals(&e_xy.data_sets[0].cells[0]));

        let warn_substr = if p1_is_ood { "outside transform domain" } else { "spread blanked" };
        assert_eq!((d_out.warnings.len(), e_out.warnings.len()), (1, 1), "{delta_name}");
        assert!(d_out.warnings[0].contains(warn_substr) && e_out.warnings[0].contains(warn_substr), "{delta_name}");
        if p1_is_ood {
            assert_cells_3(&d_xy.data_sets[0].cells[1], [Empty, Empty, Num(4.0)], (LINEAR_TOL, 0.0), &format!("{delta_name} r1"));
            assert_cells_3(&e_xy.data_sets[0].cells[1], [Empty, Empty, Num(4.0)], (LINEAR_TOL, 0.0), &format!("{ep_name} r1"));
        } else {
            cf.assert_assertion("math_uncertainty_proportions_mpmath", "arcsin_sqrt_r1", cells_3_opt_vals(&d_xy.data_sets[0].cells[1]));
            cf.assert_assertion("math_uncertainty_proportions_mpmath", "arcsin_sqrt_r1", cells_3_opt_vals(&e_xy.data_sets[0].cells[1]));
        }
    }

    // Typed AnalysisSpec -> ResultSheet check for Math transform (Logit + ReplicateEndpoints).
    let math_spec = TransformAnalysisSpec::Math {
        x_transform: None,
        y_transform: Some(MathTransformPreset::Logit),
        error_propagation: ErrorPropagationMode::ReplicateEndpoints,
        pharmacology_preset: None,
        interchange_xy: false,
        zero_x_substitute: None,
        asymmetric_ci_policy: Default::default(),
    };
    let math_analysis = AnalysisSpec::new("an-math-logit", "xy-math-prop", AnalysisKind::Transform(math_spec)).unwrap();
    let math_res = execute_analysis_transform(&prop_s, &math_analysis, &ctx).unwrap();
    assert_eq!(math_res.status, ResultStatus::UpToDate);
    assert_eq!(math_res.title(), "Transform");
    let math_data = as_xy(math_res.analyzable_data.as_ref().unwrap());
    cf.assert_assertion(
        "math_uncertainty_proportions_mpmath",
        "result_sheet_logit_ep_sem",
        math_data.data_sets[0].cells[0][1].active_number().unwrap(),
    );
}

#[test]
fn math_transform_decreasing_monotone_endpoints_preserve_lower_upper_ordering() {
    let cf = load_normalization_oracles();
    let ctx = TransformContext::default();
    let ul_s = xy_3sub_clean(
        "xy-ul-dec",
        SubcolumnMode::UpperLowerLimits,
        &[1.0, 2.0],
        &[("Limits", &[[Some(2.0), Some(1.2), Some(4.0)], [Some(2.0), Some(-1.0), Some(4.0)]])],
    );

    for (preset, name) in [
        (MathTransformPreset::Reciprocal, "ul_reciprocal"),
        (MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 }, "ul_neg_log_m"),
    ] {
        let spec = TransformAnalysisSpec::Math {
            x_transform: None,
            y_transform: Some(preset),
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: Default::default(),
        };
        let out = execute_transform(&ul_s, &spec, &ctx).unwrap();
        let row0 = &as_xy(&out.data_sheet).data_sets[0].cells[0];
        cf.assert_assertion("math_decreasing_endpoints_mpmath", name, cells_3_opt_vals(row0));
        let bounds = SubcolumnMode::UpperLowerLimits.explicit_bounds(row0).unwrap();
        assert!(bounds.lower < bounds.center && bounds.center < bounds.upper, "{name}: {bounds:?}");
    }

    // Out-of-domain lower limit (-1.0) under Ln blanks Lower while keeping Mean & Upper and emitting a warning (#55).
    let ln_ul = execute_math_op(&ul_s, &MathTransformOp::Ln, ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
    assert_eq!(ln_ul.warnings.len(), 1);
    assert!(ln_ul.warnings[0].contains("lower bound -1 outside transform domain"));
    cf.assert_assertion("math_decreasing_endpoints_mpmath", "ul_ln_r1", cells_3_opt_vals(&as_xy(&ln_ul.data_sheet).data_sets[0].cells[1]));

    // Partial-OOD lower limit (0.0) under decreasing Reciprocal maps Upper=4.0 to Lower=0.25 and leaves Upper Empty.
    let rec_partial_s = xy_3sub_clean("xy-ul-rec-ood", SubcolumnMode::UpperLowerLimits, &[1.0], &[("Lim", &[[Some(2.0), Some(0.0), Some(4.0)]])]);
    let rec_partial = execute_math_op(&rec_partial_s, &MathTransformOp::Reciprocal, ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
    cf.assert_assertion(
        "math_decreasing_endpoints_mpmath",
        "ul_rec_partial",
        cells_3_opt_vals(&as_xy(&rec_partial.data_sheet).data_sets[0].cells[0]),
    );

    // MedianIqr decreasing endpoint ordering: [Median=2.0, Q1=1.2, Q3=4.0] under Reciprocal.
    let iqr_s = xy_3sub_clean("xy-iqr-dec", SubcolumnMode::MedianIqr, &[1.0], &[("IQR", &[[Some(2.0), Some(1.2), Some(4.0)]])]);
    let iqr_out = execute_math_op(&iqr_s, &MathTransformOp::Reciprocal, ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
    let iqr_row = &as_xy(&iqr_out.data_sheet).data_sets[0].cells[0];
    cf.assert_assertion("math_decreasing_endpoints_mpmath", "iqr_reciprocal", cells_3_opt_vals(iqr_row));
    let iqr_bounds = SubcolumnMode::MedianIqr.explicit_bounds(iqr_row).unwrap();
    assert!(iqr_bounds.lower < iqr_bounds.center && iqr_bounds.center < iqr_bounds.upper);

    // MeanLowHigh half-OOD & full-OOD under Ln.
    let lh_ood_s = xy_3sub_clean(
        "xy-lh-ood",
        SubcolumnMode::MeanLowHigh,
        &[1.0, 2.0],
        &[("LH", &[[Some(0.5), Some(0.75), Some(0.5)], [Some(-0.5), Some(0.2), Some(0.3)]])],
    );
    let lh_ood_d = execute_math_op(&lh_ood_s, &MathTransformOp::Ln, ErrorPropagationMode::FirstOrderDeltaMethod, &ctx).unwrap();
    let lh_ood_e = execute_math_op(&lh_ood_s, &MathTransformOp::Ln, ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
    assert_eq!(lh_ood_d.warnings.len(), 1);
    assert!(lh_ood_d.warnings[0].contains("row 2 of \"LH\"") && lh_ood_d.warnings[0].contains("outside transform domain"));
    assert_eq!(lh_ood_e.warnings.len(), 2);
    assert!(lh_ood_e.warnings[0].contains("row 1 of \"LH\"") && lh_ood_e.warnings[0].contains("error bounds blanked"));
    cf.assert_assertion("math_decreasing_endpoints_mpmath", "lh_ood_delta_r0", cells_3_opt_vals(&as_xy(&lh_ood_d.data_sheet).data_sets[0].cells[0]));
    cf.assert_assertion("math_decreasing_endpoints_mpmath", "lh_ood_ep_r0", cells_3_opt_vals(&as_xy(&lh_ood_e.data_sheet).data_sets[0].cells[0]));
    assert_cells_3(&as_xy(&lh_ood_d.data_sheet).data_sets[0].cells[1], [Empty, Empty, Empty], (LINEAR_TOL, 0.0), "lh ood delta r1");
    assert_cells_3(&as_xy(&lh_ood_e.data_sheet).data_sets[0].cells[1], [Empty, Empty, Empty], (LINEAR_TOL, 0.0), "lh ood ep r1");

    // MeanLowHigh: [Mean=2.0, -Error=0.8, +Error=2.0] under decreasing transforms.
    let lh_s = xy_3sub_clean("xy-lh-dec", SubcolumnMode::MeanLowHigh, &[1.0], &[("Asym", &[[Some(2.0), Some(0.8), Some(2.0)]])]);
    for (preset, ep_name, dl_name) in [
        (MathTransformPreset::Reciprocal, "lh_reciprocal_ep", "lh_reciprocal_delta"),
        (MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 }, "lh_neg_log_m_ep", "lh_neg_log_m_delta"),
    ] {
        let op = MathTransformOp::Preset(preset);
        let ep_out = execute_math_transform(&lh_s, None, Some(&op), ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
        let dl_out = execute_math_transform(&lh_s, None, Some(&op), ErrorPropagationMode::FirstOrderDeltaMethod, &ctx).unwrap();
        cf.assert_assertion("math_decreasing_endpoints_mpmath", ep_name, cells_3_opt_vals(&as_xy(&ep_out.data_sheet).data_sets[0].cells[0]));
        cf.assert_assertion("math_decreasing_endpoints_mpmath", dl_name, cells_3_opt_vals(&as_xy(&dl_out.data_sheet).data_sets[0].cells[0]));
    }
}

#[test]
fn baseline_first_and_last_linear_affine_invariance_unbalanced_and_equal_anchor() {
    // Noiseless affine series y(r) = -5 + 3*r across 8 rows with blanks, excluded outliers, and unbalanced replicates.
    let e = empty();
    let rep_s = grouped_sheet(
        "aff-unbal",
        SubcolumnMode::RawReplicates(3),
        &[],
        &[(
            "UnbalancedAffine",
            &[
                &[num(-5.0), e.clone(), e.clone()],
                &[num(-2.0), num(-2.0), num(-2.0)],
                &[num(1.0), excl(999.0), num(1.0)],
                &[e.clone(), e.clone(), e.clone()],
                &[num(7.0), num(7.0), e.clone()],
                &[num(10.0), excl(500.0), num(10.0)],
                &[num(13.0), e.clone(), e],
                &[num(16.0), num(16.0), num(16.0)],
            ],
        )],
    );
    let ctx = TransformContext::default();
    let kind = BaselineKind::FirstAndLastLinear { first_k: 3, last_k: 3 };

    for (op, expected) in [(BaselineOperation::Difference, 0.0), (BaselineOperation::Ratio, 1.0)] {
        let out = execute_remove_baseline_kind(&rep_s, &kind, op, &ctx).unwrap();
        let mut checked = 0usize;
        for (r, row) in as_grouped(&out.data_sheet).data_sets[0].cells.iter().enumerate() {
            for cell in row {
                if let Some(v) = cell.active_number() {
                    assert_approx_eq(v, expected, LINEAR_TOL, 0.0, &format!("affine {op:?} invariance row {r}"));
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 14, "expected all 14 active replicate cells to be verified for {op:?}");
    }

    // Overlapping windows collapsing to identical active row coordinate (r = 2, B = 10.0) avoid 0/0 NaN.
    let overlap_s = col_sheet("base-equal-anchor", &[("SingleShared", &[empty(), empty(), num(10.0), empty(), empty()])]);
    let overlap_diff = execute_remove_baseline_kind(&overlap_s, &kind, BaselineOperation::Difference, &ctx).unwrap();
    assert!(overlap_diff.warnings.is_empty());
    assert_col_vals(&overlap_diff.data_sheet, 0, &[None, None, Some(0.0), None, None], &[], LINEAR_TOL, "overlapping identical anchor row");
}
