#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Exhaustive and seeded non-default untouched-dialog guard tests for ALL `TransformAnalysisSpec`
//! dialogs (`transform_modals`): Math (X/Y/X+Y, tiny constants, zero-X substitutes, pharmacology),
//! Normalize, RemoveBaseline, Transpose, PruneRows, SelectAndTransform (MV Filter 4-tab &
//! Extract/Rearrange 2-tab), Simulate (XY/Column/Contingency2x2), and RandomSample.

use curvebook_doc::{
    AnalysisKind, AsymmetricCiTransformPolicy, BaselineKind, BaselineOperation, ColumnSimulationSpec, ContingencySimDesign,
    ContingencySimulationSpec, DerivedColumnFormula, ErrorPropagationMode, ExtractColumnRef, ExtractRoleBindings, FileConstantKind, HookSource,
    MathTransformPreset, NormalizeAnchor, PharmacologyTransformPreset, SheetId, SimulationMode, SimulationNoise, TableKind, TransformAnalysisSpec,
};

use super::{
    SHEET_COL_4, SHEET_GRP_3X4, SHEET_INFO_CONSTANTS, SHEET_MV_LONG, SHEET_RES_UPSTREAM, SHEET_XY_DOSE_ZERO, SHEET_XY_PROP, SHEET_XY_SINGLE_ZERO,
    SHEET_XY_SUMMARY, SavedDialogCase, SeededRng, SpecMetaOverrides, run_case_batch,
};

/// Compile-time exhaustiveness witness over ALL `TransformAnalysisSpec` variants so adding a new
/// transform variant forces explicit guard coverage.
fn assert_transform_variant_covered(spec: &TransformAnalysisSpec) -> &'static str {
    match spec {
        TransformAnalysisSpec::Math { .. } => "Math",
        TransformAnalysisSpec::Normalize { .. } => "Normalize",
        TransformAnalysisSpec::RemoveBaseline { .. } => "RemoveBaseline",
        TransformAnalysisSpec::Transpose { .. } => "Transpose",
        TransformAnalysisSpec::PruneRows { .. } => "PruneRows",
        TransformAnalysisSpec::SelectAndTransform { .. } => "SelectAndTransform",
        TransformAnalysisSpec::Simulate { .. } => "Simulate",
        TransformAnalysisSpec::RandomSample { .. } => "RandomSample",
    }
}

/// Compile-time exhaustiveness witness over ALL `MathTransformPreset` variants.
fn assert_math_preset_covered(preset: MathTransformPreset) -> &'static str {
    match preset {
        MathTransformPreset::Ln => "Ln",
        MathTransformPreset::Log10 => "Log10",
        MathTransformPreset::Log2 => "Log2",
        MathTransformPreset::Exp10 => "Exp10",
        MathTransformPreset::Exp => "Exp",
        MathTransformPreset::Reciprocal => "Reciprocal",
        MathTransformPreset::Sqrt => "Sqrt",
        MathTransformPreset::Square => "Square",
        MathTransformPreset::Logit => "Logit",
        MathTransformPreset::Probit => "Probit",
        MathTransformPreset::ArcsinSqrt => "ArcsinSqrt",
        MathTransformPreset::LinearScale { .. } => "LinearScale",
        MathTransformPreset::ConcentrationToLogM { .. } => "ConcentrationToLogM",
        MathTransformPreset::ConcentrationToNegativeLogM { .. } => "ConcentrationToNegativeLogM",
    }
}

/// Compile-time exhaustiveness witness over ALL `PharmacologyTransformPreset` variants.
fn assert_pharmacology_preset_covered(preset: PharmacologyTransformPreset) -> &'static str {
    match preset {
        PharmacologyTransformPreset::LineweaverBurk => "LineweaverBurk",
        PharmacologyTransformPreset::EadieHofstee => "EadieHofstee",
        PharmacologyTransformPreset::HanesWoolf => "HanesWoolf",
        PharmacologyTransformPreset::Scatchard => "Scatchard",
        PharmacologyTransformPreset::Hill { .. } => "Hill",
    }
}

/// Compile-time exhaustiveness witness over ALL `NormalizeAnchor` variants.
fn assert_normalize_anchor_covered(anchor: &NormalizeAnchor) -> &'static str {
    match anchor {
        NormalizeAnchor::ColumnMin => "ColumnMin",
        NormalizeAnchor::ColumnMax => "ColumnMax",
        NormalizeAnchor::ColumnSum => "ColumnSum",
        NormalizeAnchor::FirstRow => "FirstRow",
        NormalizeAnchor::LastRow => "LastRow",
        NormalizeAnchor::FixedValue(_) => "FixedValue",
        NormalizeAnchor::ControlColumnMean { .. } => "ControlColumnMean",
        NormalizeAnchor::Hooked(_) => "Hooked",
    }
}

/// Compile-time exhaustiveness witness over ALL `BaselineKind` variants.
fn assert_baseline_kind_covered(kind: &BaselineKind) -> &'static str {
    match kind {
        BaselineKind::ColumnsRowWise(_) => "ColumnsRowWise",
        BaselineKind::ColumnsMean(_) => "ColumnsMean",
        BaselineKind::Constant(_) => "Constant",
        BaselineKind::RowRangeMean { .. } => "RowRangeMean",
        BaselineKind::FirstAndLastLinear { .. } => "FirstAndLastLinear",
        BaselineKind::PairedEveryOtherColumn => "PairedEveryOtherColumn",
        BaselineKind::OlsLinearWithX { .. } => "OlsLinearWithX",
    }
}

/// Compile-time exhaustiveness witness over ALL `BaselineOperation` variants.
fn assert_baseline_op_covered(op: BaselineOperation) -> &'static str {
    match op {
        BaselineOperation::Difference => "Difference",
        BaselineOperation::Ratio => "Ratio",
        BaselineOperation::PercentChange => "PercentChange",
        BaselineOperation::FractionalChange => "FractionalChange",
        BaselineOperation::Add => "Add",
        BaselineOperation::Multiply => "Multiply",
    }
}

/// Compile-time exhaustiveness witness over ALL `SimulationNoise` variants.
fn assert_sim_noise_covered(noise: SimulationNoise) -> &'static str {
    match noise {
        SimulationNoise::None => "None",
        SimulationNoise::Gaussian { .. } => "Gaussian",
        SimulationNoise::RelativePercent { .. } => "RelativePercent",
        SimulationNoise::Poisson => "Poisson",
    }
}

/// Compile-time exhaustiveness witness over ALL `SimulationMode` variants.
fn assert_sim_mode_covered(mode: &SimulationMode) -> &'static str {
    match mode {
        SimulationMode::XyCurve => "XyCurve",
        SimulationMode::Contingency2x2(_) => "Contingency2x2",
        SimulationMode::Column(_) => "Column",
    }
}

struct MathSpecInput<'a> {
    label: String,
    sheet: &'a str,
    x_transform: Option<MathTransformPreset>,
    y_transform: Option<MathTransformPreset>,
    error_propagation: ErrorPropagationMode,
    pharmacology_preset: Option<PharmacologyTransformPreset>,
    interchange_xy: bool,
    zero_x_substitute: Option<f64>,
    asymmetric_ci_policy: AsymmetricCiTransformPolicy,
}

fn math_case(input: MathSpecInput<'_>) -> SavedDialogCase {
    let MathSpecInput {
        label,
        sheet,
        x_transform,
        y_transform,
        error_propagation,
        pharmacology_preset,
        interchange_xy,
        zero_x_substitute,
        asymmetric_ci_policy,
    } = input;
    if let Some(x) = x_transform {
        let _ = assert_math_preset_covered(x);
    }
    if let Some(y) = y_transform {
        let _ = assert_math_preset_covered(y);
    }
    if let Some(p) = pharmacology_preset {
        let _ = assert_pharmacology_preset_covered(p);
    }
    let spec = TransformAnalysisSpec::Math {
        x_transform,
        y_transform,
        error_propagation,
        pharmacology_preset,
        interchange_xy,
        zero_x_substitute,
        asymmetric_ci_policy,
    };
    let _ = assert_transform_variant_covered(&spec);
    SavedDialogCase::new(label, sheet, AnalysisKind::Transform(spec)).with_min_tabs(2)
}

fn build_math_transform_cases() -> Vec<SavedDialogCase> {
    let mut rng = SeededRng::new(0x5452_414E_5346_0001);
    let mut cases = Vec::new();

    // 1. X-only transforms including every logarithmic/concentration mode + zero-X substitutes (small & high-precision).
    let x_only_specs: &[(&str, &str, MathTransformPreset, Option<f64>)] = &[
        ("math_x_log10_zero_1e-9", SHEET_XY_DOSE_ZERO, MathTransformPreset::Log10, Some(1e-9)),
        ("math_x_ln_zero_1e-12", SHEET_XY_DOSE_ZERO, MathTransformPreset::Ln, Some(1e-12)),
        ("math_x_log2_zero_5e-7", SHEET_XY_DOSE_ZERO, MathTransformPreset::Log2, Some(0.000_000_5)),
        ("math_x_exp10_with_zero_sub", SHEET_XY_DOSE_ZERO, MathTransformPreset::Exp10, Some(1e-6)),
        ("math_x_exp", SHEET_XY_PROP, MathTransformPreset::Exp, None),
        ("math_x_reciprocal_zero_1e-4", SHEET_XY_DOSE_ZERO, MathTransformPreset::Reciprocal, Some(1e-4)),
        ("math_x_sqrt", SHEET_XY_DOSE_ZERO, MathTransformPreset::Sqrt, None),
        ("math_x_square", SHEET_XY_DOSE_ZERO, MathTransformPreset::Square, None),
        ("math_x_logit", SHEET_XY_PROP, MathTransformPreset::Logit, None),
        ("math_x_probit", SHEET_XY_PROP, MathTransformPreset::Probit, None),
        ("math_x_arcsin_sqrt", SHEET_XY_PROP, MathTransformPreset::ArcsinSqrt, None),
        ("math_x_linear_scale_tiny", SHEET_XY_DOSE_ZERO, MathTransformPreset::LinearScale { slope: 1e-9, intercept: -2.5e-6 }, None),
        ("math_x_conc_log_m_nm_zero_1e-3", SHEET_XY_DOSE_ZERO, MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-9 }, Some(1e-3)),
        (
            "math_x_conc_log_m_pm_zero_exact",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-12 },
            Some(0.000_123_456_789),
        ),
        (
            "math_x_conc_log_m_custom_factor",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 2.5e-5 },
            Some(1.25e-7),
        ),
        (
            "math_x_conc_neg_log_m_um_zero_1e-6",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 },
            Some(1e-6),
        ),
        (
            "math_x_conc_neg_log_m_m_zero_1e-12",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1.0 },
            Some(1e-12),
        ),
    ];
    for &(label, sheet, x_preset, zero_sub) in x_only_specs {
        cases.push(math_case(MathSpecInput {
            label: label.to_owned(),
            sheet,
            x_transform: Some(x_preset),
            y_transform: None,
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: zero_sub,
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
        }));
    }

    // 2. Y-only transforms: every preset + Constant-K (Add/Multiply/Divide) with very small, negative,
    // large, high-precision, and general affine (slope != 1 && intercept != 0) constants.
    let y_only_specs: &[(&str, &str, MathTransformPreset, ErrorPropagationMode, AsymmetricCiTransformPolicy)] = &[
        (
            "math_y_log10_delta",
            SHEET_XY_SUMMARY,
            MathTransformPreset::Log10,
            ErrorPropagationMode::FirstOrderDeltaMethod,
            AsymmetricCiTransformPolicy::AsymmetricEndpoints,
        ),
        ("math_y_ln_omit_ci", SHEET_XY_SUMMARY, MathTransformPreset::Ln, ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::Omit),
        (
            "math_y_log2",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::Log2,
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        ("math_y_exp10", SHEET_XY_PROP, MathTransformPreset::Exp10, ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::Default),
        ("math_y_exp", SHEET_XY_PROP, MathTransformPreset::Exp, ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::Default),
        (
            "math_y_reciprocal",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::Reciprocal,
            ErrorPropagationMode::FirstOrderDeltaMethod,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_sqrt",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::Sqrt,
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_square",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::Square,
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        ("math_y_logit", SHEET_XY_PROP, MathTransformPreset::Logit, ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::Default),
        ("math_y_probit", SHEET_XY_PROP, MathTransformPreset::Probit, ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::Default),
        (
            "math_y_arcsin_sqrt",
            SHEET_XY_PROP,
            MathTransformPreset::ArcsinSqrt,
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        // Very small / exact LinearScale constants (Y + K, Y * K, Y / K, and general a*Y + b).
        (
            "math_y_add_1e-9",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1.0, intercept: 1e-9 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_add_5e-13",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1.0, intercept: 5e-13 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_add_neg_0.0000005",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1.0, intercept: -0.000_000_5 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_mul_1e-6",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1e-6, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_mul_1e-12",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1e-12, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_mul_1_plus_1e-13",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1.0 + 1e-13, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_div_49",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1.0 / 49.0, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_mul_0_3_ulp",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 0.3, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_identity_linear_scale",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1.0, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_mul_neg_3.25",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: -3.25, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_mul_large_1e8",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 1e8, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_mul_subnormal_5e-324",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 5e-324, intercept: 0.0 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
        (
            "math_y_affine_both_slope_and_intercept",
            SHEET_XY_DOSE_ZERO,
            MathTransformPreset::LinearScale { slope: 2.5, intercept: 1.25e-6 },
            ErrorPropagationMode::ReplicateEndpoints,
            AsymmetricCiTransformPolicy::Default,
        ),
    ];
    for &(label, sheet, y_preset, ep, ci_pol) in y_only_specs {
        cases.push(math_case(MathSpecInput {
            label: label.to_owned(),
            sheet,
            x_transform: None,
            y_transform: Some(y_preset),
            error_propagation: ep,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: ci_pol,
        }));
    }

    // 3. Combined X + Y transforms, interchange_xy, subset selection, and zero-X substitute with non-log X.
    cases.push(math_case(MathSpecInput {
        label: String::from("math_xy_combined_conc_and_tiny_k_interchange"),
        sheet: SHEET_XY_SINGLE_ZERO,
        x_transform: Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-6 }),
        y_transform: Some(MathTransformPreset::LinearScale { slope: 1e-9, intercept: 0.0 }),
        error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
        pharmacology_preset: None,
        interchange_xy: true,
        zero_x_substitute: Some(1e-5),
        asymmetric_ci_policy: AsymmetricCiTransformPolicy::AsymmetricEndpoints,
    }));
    cases.push(
        math_case(MathSpecInput {
            label: String::from("math_xy_subset_single_col_interchange"),
            sheet: SHEET_XY_DOSE_ZERO,
            x_transform: Some(MathTransformPreset::Log10),
            y_transform: Some(MathTransformPreset::Sqrt),
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: true,
            zero_x_substitute: Some(1e-8),
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
        })
        .with_meta(SpecMetaOverrides { selected_data_sets: vec![1], ..Default::default() }),
    );
    cases.push(math_case(MathSpecInput {
        label: String::from("math_y_only_with_saved_zero_x_substitute"),
        sheet: SHEET_XY_DOSE_ZERO,
        x_transform: None,
        y_transform: Some(MathTransformPreset::Log10),
        error_propagation: ErrorPropagationMode::ReplicateEndpoints,
        pharmacology_preset: None,
        interchange_xy: false,
        zero_x_substitute: Some(0.001),
        asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
    }));

    // 4. Pharmacology & kinetics presets (all 5 variants, with and without zero-X substitute).
    let pharm_cases: &[(&str, &str, PharmacologyTransformPreset, Option<f64>)] = &[
        ("math_pharm_lineweaver_burk_zero_sub", SHEET_XY_DOSE_ZERO, PharmacologyTransformPreset::LineweaverBurk, Some(1e-5)),
        ("math_pharm_eadie_hofstee", SHEET_XY_SINGLE_ZERO, PharmacologyTransformPreset::EadieHofstee, None),
        ("math_pharm_hanes_woolf", SHEET_XY_DOSE_ZERO, PharmacologyTransformPreset::HanesWoolf, Some(1e-6)),
        ("math_pharm_scatchard", SHEET_XY_SINGLE_ZERO, PharmacologyTransformPreset::Scatchard, None),
        ("math_pharm_hill_auto_ymax", SHEET_XY_DOSE_ZERO, PharmacologyTransformPreset::Hill { y_max: None }, Some(1e-9)),
        ("math_pharm_hill_fixed_ymax", SHEET_XY_DOSE_ZERO, PharmacologyTransformPreset::Hill { y_max: Some(105.25) }, None),
    ];
    for &(label, sheet, preset, zero_sub) in pharm_cases {
        cases.push(math_case(MathSpecInput {
            label: label.to_owned(),
            sheet,
            x_transform: None,
            y_transform: None,
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: Some(preset),
            interchange_xy: false,
            zero_x_substitute: zero_sub,
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
        }));
    }

    // 5. Seeded randomized non-default X+Y Math combinations for extra breadth.
    let x_pool = [
        None,
        Some(MathTransformPreset::Log10),
        Some(MathTransformPreset::Ln),
        Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-3 }),
        Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-9 }),
        Some(MathTransformPreset::Reciprocal),
    ];
    let y_pool = [
        None,
        Some(MathTransformPreset::Log10),
        Some(MathTransformPreset::Log2),
        Some(MathTransformPreset::Reciprocal),
        Some(MathTransformPreset::LinearScale { slope: 1.0, intercept: 1.234_567_89e-6 }),
        Some(MathTransformPreset::LinearScale { slope: 7.5e-8, intercept: 0.0 }),
    ];
    let zero_pool = [None, Some(1e-11), Some(3.75e-7), Some(0.0025)];
    for i in 0..6 {
        let x = *rng.choose(&x_pool);
        let y = *rng.choose(&y_pool);
        if x.is_none() && y.is_none() {
            continue;
        }
        let z = *rng.choose(&zero_pool);
        let ep = if rng.next_bool() { ErrorPropagationMode::FirstOrderDeltaMethod } else { ErrorPropagationMode::ReplicateEndpoints };
        cases.push(math_case(MathSpecInput {
            label: format!("math_seeded_{i}"),
            sheet: SHEET_XY_DOSE_ZERO,
            x_transform: x,
            y_transform: y,
            error_propagation: ep,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: z,
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
        }));
    }

    cases
}

fn build_normalize_and_baseline_cases() -> Vec<SavedDialogCase> {
    let mut cases = Vec::new();

    // All NormalizeAnchor variants + tiny/high-precision fixed anchors + hooks + output_percent/per_data_set combos.
    let norm_specs: &[(&str, &str, NormalizeAnchor, NormalizeAnchor, bool, bool)] = &[
        ("norm_min_max_fraction_pooled", SHEET_COL_4, NormalizeAnchor::ColumnMin, NormalizeAnchor::ColumnMax, false, false),
        ("norm_first_last_percent", SHEET_COL_4, NormalizeAnchor::FirstRow, NormalizeAnchor::LastRow, true, true),
        ("norm_fixed_zero_sum_fraction", SHEET_COL_4, NormalizeAnchor::FixedValue(0.0), NormalizeAnchor::ColumnSum, false, true),
        ("norm_fixed_tiny_and_precise", SHEET_COL_4, NormalizeAnchor::FixedValue(1e-12), NormalizeAnchor::FixedValue(100.0 / 3.0), true, false),
        ("norm_fixed_neg_and_small", SHEET_COL_4, NormalizeAnchor::FixedValue(-0.000_005), NormalizeAnchor::FixedValue(0.000_012_3), false, true),
        (
            "norm_control_col_means",
            SHEET_COL_4,
            NormalizeAnchor::ControlColumnMean { column: 0 },
            NormalizeAnchor::ControlColumnMean { column: 1 },
            true,
            false,
        ),
        (
            "norm_hooked_info_and_result",
            SHEET_COL_4,
            NormalizeAnchor::Hooked(HookSource::InfoConstant {
                info_sheet_id: Some(SheetId::new(SHEET_INFO_CONSTANTS)),
                constant_name: String::from("MinPlate"),
            }),
            NormalizeAnchor::Hooked(HookSource::ResultScalar {
                result_sheet_id: SheetId::new(SHEET_RES_UPSTREAM),
                parameter_key: String::from("Vmax"),
                data_set_index: Some(0),
            }),
            true,
            true,
        ),
        (
            "norm_hooked_col_title_and_file",
            SHEET_XY_DOSE_ZERO,
            NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new(SHEET_XY_DOSE_ZERO), data_set_index: 0 }),
            NormalizeAnchor::Hooked(HookSource::FileConstant(FileConstantKind::DataSheetCount)),
            false,
            true,
        ),
        ("norm_unusual_swapped_anchors", SHEET_COL_4, NormalizeAnchor::LastRow, NormalizeAnchor::FirstRow, true, true),
    ];
    for (label, sheet, zero_anchor, hundred_anchor, output_percent, per_data_set) in norm_specs {
        let _ = assert_normalize_anchor_covered(zero_anchor);
        let _ = assert_normalize_anchor_covered(hundred_anchor);
        let spec = TransformAnalysisSpec::Normalize {
            zero_anchor: zero_anchor.clone(),
            hundred_anchor: hundred_anchor.clone(),
            output_percent: *output_percent,
            per_data_set: *per_data_set,
        };
        let _ = assert_transform_variant_covered(&spec);
        cases.push(SavedDialogCase::new(*label, *sheet, AnalysisKind::Transform(spec)));
    }

    // All BaselineKind x BaselineOperation combinations + tiny/high-precision constant + retain_unselected_columns.
    struct RemoveBaselineCaseDef {
        label: &'static str,
        sheet: &'static str,
        baseline_columns: Vec<usize>,
        operation: BaselineOperation,
        baseline_kind: Option<BaselineKind>,
        retain_unselected_columns: bool,
    }
    let rb_specs = [
        RemoveBaselineCaseDef {
            label: "rb_default_cols_rowwise_diff",
            sheet: SHEET_COL_4,
            baseline_columns: vec![0, 1],
            operation: BaselineOperation::Difference,
            baseline_kind: None,
            retain_unselected_columns: true,
        },
        RemoveBaselineCaseDef {
            label: "rb_explicit_cols_rowwise_matching_cols",
            sheet: SHEET_COL_4,
            baseline_columns: vec![0, 1],
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::ColumnsRowWise(vec![0, 1])),
            retain_unselected_columns: false,
        },
        RemoveBaselineCaseDef {
            label: "rb_cols_mean_empty_legacy_cols",
            sheet: SHEET_COL_4,
            baseline_columns: vec![],
            operation: BaselineOperation::PercentChange,
            baseline_kind: Some(BaselineKind::ColumnsMean(vec![0, 1])),
            retain_unselected_columns: true,
        },
        RemoveBaselineCaseDef {
            label: "rb_cols_mean_matching_cols",
            sheet: SHEET_COL_4,
            baseline_columns: vec![0, 1],
            operation: BaselineOperation::PercentChange,
            baseline_kind: Some(BaselineKind::ColumnsMean(vec![0, 1])),
            retain_unselected_columns: true,
        },
        RemoveBaselineCaseDef {
            label: "rb_row_range_mean_frac",
            sheet: SHEET_COL_4,
            baseline_columns: vec![],
            operation: BaselineOperation::FractionalChange,
            baseline_kind: Some(BaselineKind::RowRangeMean { start_row: 1, end_row: 3 }),
            retain_unselected_columns: false,
        },
        RemoveBaselineCaseDef {
            label: "rb_constant_tiny_1e-12_add",
            sheet: SHEET_COL_4,
            baseline_columns: vec![],
            operation: BaselineOperation::Add,
            baseline_kind: Some(BaselineKind::Constant(1e-12)),
            retain_unselected_columns: true,
        },
        RemoveBaselineCaseDef {
            label: "rb_constant_with_legacy_cols",
            sheet: SHEET_COL_4,
            baseline_columns: vec![0],
            operation: BaselineOperation::Difference,
            baseline_kind: Some(BaselineKind::Constant(5.0)),
            retain_unselected_columns: false,
        },
        RemoveBaselineCaseDef {
            label: "rb_constant_precise_neg_mul",
            sheet: SHEET_COL_4,
            baseline_columns: vec![],
            operation: BaselineOperation::Multiply,
            baseline_kind: Some(BaselineKind::Constant(-1.0 / 3.0)),
            retain_unselected_columns: false,
        },
        RemoveBaselineCaseDef {
            label: "rb_first_last_linear",
            sheet: SHEET_COL_4,
            baseline_columns: vec![],
            operation: BaselineOperation::Difference,
            baseline_kind: Some(BaselineKind::FirstAndLastLinear { first_k: 2, last_k: 2 }),
            retain_unselected_columns: true,
        },
        RemoveBaselineCaseDef {
            label: "rb_ols_linear_with_x",
            sheet: SHEET_XY_DOSE_ZERO,
            baseline_columns: vec![],
            operation: BaselineOperation::PercentChange,
            baseline_kind: Some(BaselineKind::OlsLinearWithX { first_k: 2, last_k: 3 }),
            retain_unselected_columns: true,
        },
        RemoveBaselineCaseDef {
            label: "rb_paired_every_other",
            sheet: SHEET_COL_4,
            baseline_columns: vec![],
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::PairedEveryOtherColumn),
            retain_unselected_columns: true,
        },
    ];
    for RemoveBaselineCaseDef { label, sheet, baseline_columns, operation, baseline_kind, retain_unselected_columns } in rb_specs {
        let _ = assert_baseline_op_covered(operation);
        if let Some(ref bk) = baseline_kind {
            let _ = assert_baseline_kind_covered(bk);
        }
        let spec = TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, baseline_kind, retain_unselected_columns };
        let _ = assert_transform_variant_covered(&spec);
        cases.push(SavedDialogCase::new(label, sheet, AnalysisKind::Transform(spec)));
    }

    cases
}

fn build_reshape_simulate_sample_cases() -> Vec<SavedDialogCase> {
    let mut cases = Vec::new();

    // 1. Transpose (both swap_row_and_column_titles values).
    for (label, sheet, swap) in [("transpose_swap_false_col", SHEET_COL_4, false), ("transpose_swap_true_grp", SHEET_GRP_3X4, true)] {
        let spec = TransformAnalysisSpec::Transpose { swap_row_and_column_titles: swap };
        let _ = assert_transform_variant_covered(&spec);
        cases.push(SavedDialogCase::new(label, sheet, AnalysisKind::Transform(spec)));
    }

    // 2. PruneRows (non-default k, both average_window settings).
    for (label, sheet, k, avg) in [
        ("prune_k3_sample", SHEET_XY_DOSE_ZERO, 3, false),
        ("prune_k4_average", SHEET_XY_DOSE_ZERO, 4, true),
        ("prune_k1_average", SHEET_COL_4, 1, true),
    ] {
        let spec = TransformAnalysisSpec::PruneRows { every_k_rows: k, average_window: avg };
        let _ = assert_transform_variant_covered(&spec);
        cases.push(SavedDialogCase::new(label, sheet, AnalysisKind::Transform(spec)));
    }

    // 3. SelectAndTransform — MV Filter & Transform mode (4 tabs: roles = None).
    let mv_filter_spec = TransformAnalysisSpec::SelectAndTransform {
        filter_formula: Some(String::from("[Dose] >= 1 && [Group] == \"Tx\"")),
        target_archetype: TableKind::MultipleVariables,
        derived_columns: vec![DerivedColumnFormula::new("LogDose", "log10([Dose])"), DerivedColumnFormula::new("Ratio", "[Response2] / [Response]")],
        complete_rows_only: true,
        subject_column: None,
        row_title_column: Some(5),
        contingency_count_column: None,
        include_variable_name_prefixes: true,
        roles: None,
    };
    let _ = assert_transform_variant_covered(&mv_filter_spec);
    cases.push(
        SavedDialogCase::new("select_mv_filter_4tab_mv_target", SHEET_MV_LONG, AnalysisKind::Transform(mv_filter_spec))
            .with_min_tabs(4)
            .with_meta(SpecMetaOverrides { selected_data_sets: vec![0, 2, 3, 4], ..Default::default() }),
    );
    let mv_filter_col_spec = TransformAnalysisSpec::SelectAndTransform {
        filter_formula: Some(String::from("[Dose] >= 1")),
        target_archetype: TableKind::Column,
        derived_columns: vec![],
        complete_rows_only: true,
        subject_column: Some(5),
        row_title_column: None,
        contingency_count_column: None,
        include_variable_name_prefixes: true,
        roles: None,
    };
    cases.push(
        SavedDialogCase::new("select_mv_filter_4tab_col_subject", SHEET_MV_LONG, AnalysisKind::Transform(mv_filter_col_spec))
            .with_min_tabs(4)
            .with_meta(SpecMetaOverrides { selected_data_sets: vec![0, 3, 5], ..Default::default() }),
    );

    // 4. SelectAndTransform — Extract & Rearrange mode (2 tabs: roles = Some(non-empty)), targeting Xy, Column, Grouped (replicate & subject), Contingency.
    struct ExtractCaseDef {
        label: &'static str,
        target: TableKind,
        roles: ExtractRoleBindings,
        complete: bool,
        prefixes: bool,
        row_title_col: Option<usize>,
    }
    let extract_specs = [
        ExtractCaseDef {
            label: "extract_mv_to_xy",
            target: TableKind::Xy,
            roles: ExtractRoleBindings {
                x: Some(ExtractColumnRef::Name(String::from("Dose"))),
                response: Some(ExtractColumnRef::Name(String::from("Response"))),
                group: Some(ExtractColumnRef::Name(String::from("Group"))),
                replicate: Some(ExtractColumnRef::Name(String::from("Batch"))),
                ..Default::default()
            },
            complete: true,
            prefixes: true,
            row_title_col: None,
        },
        ExtractCaseDef {
            label: "extract_mv_to_column_subject",
            target: TableKind::Column,
            roles: ExtractRoleBindings {
                group: Some(ExtractColumnRef::Name(String::from("Group"))),
                response: Some(ExtractColumnRef::Name(String::from("Response"))),
                subject: Some(ExtractColumnRef::Name(String::from("Subject"))),
                ..Default::default()
            },
            complete: false,
            prefixes: true,
            row_title_col: None,
        },
        ExtractCaseDef {
            label: "extract_mv_to_grouped_replicate",
            target: TableKind::Grouped,
            roles: ExtractRoleBindings {
                row_factor: Some(ExtractColumnRef::Name(String::from("Group"))),
                column_factor: Some(ExtractColumnRef::Name(String::from("Batch"))),
                response: Some(ExtractColumnRef::Name(String::from("Response"))),
                replicate: Some(ExtractColumnRef::Name(String::from("Subject"))),
                ..Default::default()
            },
            complete: true,
            prefixes: false,
            row_title_col: None,
        },
        ExtractCaseDef {
            label: "extract_mv_to_grouped_subject",
            target: TableKind::Grouped,
            roles: ExtractRoleBindings {
                row_factor: Some(ExtractColumnRef::Name(String::from("Group"))),
                column_factor: Some(ExtractColumnRef::Name(String::from("Batch"))),
                response: Some(ExtractColumnRef::Name(String::from("Response"))),
                subject: Some(ExtractColumnRef::Name(String::from("Subject"))),
                ..Default::default()
            },
            complete: false,
            prefixes: true,
            row_title_col: None,
        },
        ExtractCaseDef {
            label: "extract_mv_to_contingency_count",
            target: TableKind::Contingency,
            roles: ExtractRoleBindings {
                row_factor: Some(ExtractColumnRef::Name(String::from("Group"))),
                column_factor: Some(ExtractColumnRef::Name(String::from("Batch"))),
                response: Some(ExtractColumnRef::Name(String::from("Count"))),
                ..Default::default()
            },
            complete: true,
            prefixes: true,
            row_title_col: None,
        },
        ExtractCaseDef {
            label: "extract_mv_to_xy_derived_and_row_title",
            target: TableKind::Xy,
            roles: ExtractRoleBindings {
                x: Some(ExtractColumnRef::Name(String::from("Dose"))),
                response: Some(ExtractColumnRef::Name(String::from("ScaledResp"))),
                group: Some(ExtractColumnRef::Name(String::from("Group"))),
                ..Default::default()
            },
            complete: true,
            prefixes: false,
            row_title_col: Some(5),
        },
    ];
    for ExtractCaseDef { label, target, roles, complete, prefixes, row_title_col } in extract_specs {
        let derived_columns = if label.contains("derived") { vec![DerivedColumnFormula::new("ScaledResp", "[Response] * 1.5")] } else { vec![] };
        let spec = TransformAnalysisSpec::SelectAndTransform {
            filter_formula: Some(String::from("[Dose] > 0")),
            target_archetype: target,
            derived_columns,
            complete_rows_only: complete,
            subject_column: None,
            row_title_column: row_title_col,
            contingency_count_column: None,
            include_variable_name_prefixes: prefixes,
            roles: Some(roles),
        };
        let case = SavedDialogCase::new(label, SHEET_MV_LONG, AnalysisKind::Transform(spec)).with_min_tabs(2);
        cases.push(case);
    }
    // Extract & Rearrange with derived columns AND pre-existing non-empty selected_data_sets.
    cases.push(
        SavedDialogCase::new(
            "extract_mv_to_xy_derived_with_selected_cols",
            SHEET_MV_LONG,
            AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                filter_formula: Some(String::from("[Dose] > 0")),
                target_archetype: TableKind::Xy,
                derived_columns: vec![DerivedColumnFormula::new("ScaledResp", "[Response] * 1.5")],
                complete_rows_only: false,
                subject_column: None,
                row_title_column: None,
                contingency_count_column: None,
                include_variable_name_prefixes: false,
                roles: Some(ExtractRoleBindings {
                    x: Some(ExtractColumnRef::Name(String::from("Dose"))),
                    response: Some(ExtractColumnRef::Name(String::from("ScaledResp"))),
                    group: Some(ExtractColumnRef::Name(String::from("Group"))),
                    ..Default::default()
                }),
            }),
        )
        .with_min_tabs(2)
        .with_meta(SpecMetaOverrides { selected_data_sets: vec![0, 2, 3], ..Default::default() }),
    );

    // 5. Simulate — all SimulationNoise variants + all SimulationMode variants + tiny constants & custom formula.
    let sim_specs: Vec<(&str, TransformAnalysisSpec)> = vec![
        (
            "sim_xy_4pl_gaussian_tiny_params",
            TransformAnalysisSpec::Simulate {
                seed: 1337,
                row_count: 15,
                replicates: 3,
                x_min: -9.5,
                x_max: -3.25,
                equation_id: String::from("hill_4pl"),
                parameters: vec![
                    (String::from("Bottom"), 1.25e-6),
                    (String::from("Top"), 98.75),
                    (String::from("LogEC50"), -6.543_21),
                    (String::from("HillSlope"), 1.35),
                ],
                noise: SimulationNoise::Gaussian { sd: 1.5e-4 },
                simulation_mode: Some(SimulationMode::XyCurve),
            },
        ),
        (
            "sim_xy_mm_relative_cv_tiny_km",
            TransformAnalysisSpec::Simulate {
                seed: 777,
                row_count: 12,
                replicates: 2,
                x_min: 1e-9,
                x_max: 1e-4,
                equation_id: String::from("michaelis_menten"),
                parameters: vec![(String::from("Vmax"), 120.5), (String::from("Km"), 2.5e-7)],
                noise: SimulationNoise::RelativePercent { cv_percent: 4.25 },
                simulation_mode: None,
            },
        ),
        (
            "sim_xy_custom_poisson",
            TransformAnalysisSpec::Simulate {
                seed: 2026,
                row_count: 10,
                replicates: 2,
                x_min: 1.0 / 3.0,
                x_max: 10.0 / 3.0,
                equation_id: String::from("A * x + B"),
                parameters: vec![(String::from("A"), 3.75), (String::from("B"), 100.0 / 7.0)],
                noise: SimulationNoise::Poisson,
                simulation_mode: None,
            },
        ),
        (
            "sim_column_mode_none_noise",
            TransformAnalysisSpec::Simulate {
                seed: 9001,
                row_count: 8,
                replicates: 1,
                x_min: 0.0,
                x_max: 1.0,
                equation_id: String::from("linear"),
                parameters: vec![],
                noise: SimulationNoise::None,
                simulation_mode: Some(SimulationMode::Column(ColumnSimulationSpec {
                    column_means: vec![10.5, 22.75, 35.125],
                    hooked_means: vec![],
                    within_sd: 2.25,
                    random_effect_sd: Some(1.125),
                    outlier_fraction: 0.05,
                    outlier_shift_sd: 4.0,
                })),
            },
        ),
        (
            "sim_xy_zero_sd_gaussian",
            TransformAnalysisSpec::Simulate {
                seed: 8080,
                row_count: 8,
                replicates: 2,
                x_min: 0.0,
                x_max: 10.0,
                equation_id: String::from("linear"),
                parameters: vec![(String::from("Slope"), 1.0 / 3.0), (String::from("Intercept"), 1e-12)],
                noise: SimulationNoise::Gaussian { sd: 0.0 },
                simulation_mode: None,
            },
        ),
        (
            "sim_contingency_2x2_mode",
            TransformAnalysisSpec::Simulate {
                seed: 4242,
                row_count: 2,
                replicates: 1,
                x_min: 0.0,
                x_max: 0.0,
                equation_id: String::new(),
                parameters: vec![],
                noise: SimulationNoise::None,
                simulation_mode: Some(SimulationMode::Contingency2x2(ContingencySimulationSpec {
                    design: ContingencySimDesign::FixedRowTotals,
                    cell_params: [0.35, 0.65, 0.70, 0.30],
                    fixed_totals: vec![40, 60],
                })),
            },
        ),
    ];
    for (label, spec) in sim_specs {
        let _ = assert_transform_variant_covered(&spec);
        if let TransformAnalysisSpec::Simulate { noise, ref simulation_mode, .. } = spec {
            let _ = assert_sim_noise_covered(noise);
            if let Some(m) = simulation_mode {
                let _ = assert_sim_mode_covered(m);
            }
        }
        cases.push(SavedDialogCase::new(label, SHEET_XY_DOSE_ZERO, AnalysisKind::Transform(spec)));
    }

    // 6. RandomSample — simple, stratified proportional, stratified equal, large non-JS-safe seed.
    struct RandomSampleCaseDef {
        label: &'static str,
        sheet: &'static str,
        seed: u64,
        sample_size: usize,
        stratify_column: Option<usize>,
        proportional_allocation: bool,
    }
    let sample_specs = [
        RandomSampleCaseDef {
            label: "sample_simple_unstratified",
            sheet: SHEET_MV_LONG,
            seed: 54321,
            sample_size: 6,
            stratify_column: None,
            proportional_allocation: false,
        },
        RandomSampleCaseDef {
            label: "sample_stratified_proportional",
            sheet: SHEET_MV_LONG,
            seed: 98765,
            sample_size: 8,
            stratify_column: Some(0),
            proportional_allocation: true,
        },
        RandomSampleCaseDef {
            label: "sample_stratified_equal",
            sheet: SHEET_MV_LONG,
            seed: 123_456_789,
            sample_size: 6,
            stratify_column: Some(1),
            proportional_allocation: false,
        },
        RandomSampleCaseDef {
            label: "sample_large_u64_seed",
            sheet: SHEET_COL_4,
            seed: u64::MAX - 42,
            sample_size: 4,
            stratify_column: None,
            proportional_allocation: true,
        },
    ];
    for RandomSampleCaseDef { label, sheet, seed, sample_size, stratify_column, proportional_allocation } in sample_specs {
        let spec = TransformAnalysisSpec::RandomSample { seed, sample_size, stratify_column, proportional_allocation };
        let _ = assert_transform_variant_covered(&spec);
        cases.push(SavedDialogCase::new(label, sheet, AnalysisKind::Transform(spec)));
    }

    cases
}

#[test]
fn untouched_transform_math_dialogs_dot_comma_and_cancel() {
    let cases = build_math_transform_cases();
    run_case_batch("tx-math", &cases, "en", true);
}

#[test]
fn untouched_transform_math_dialogs_comma_semicolon() {
    let cases = build_math_transform_cases();
    run_case_batch("tx-math-de", &cases, "de", false);
}

#[test]
fn untouched_transform_normalize_and_baseline_dialogs_dot_comma_and_cancel() {
    let cases = build_normalize_and_baseline_cases();
    run_case_batch("tx-norm-rb", &cases, "en", true);
}

#[test]
fn untouched_transform_normalize_and_baseline_dialogs_comma_semicolon() {
    let cases = build_normalize_and_baseline_cases();
    run_case_batch("tx-norm-rb-de", &cases, "de", false);
}

#[test]
fn untouched_transform_reshape_simulate_sample_dialogs_dot_comma_and_cancel() {
    let cases = build_reshape_simulate_sample_cases();
    run_case_batch("tx-reshape-sim", &cases, "en", true);
}

#[test]
fn untouched_transform_reshape_simulate_sample_dialogs_comma_semicolon() {
    let cases = build_reshape_simulate_sample_cases();
    run_case_batch("tx-reshape-sim-de", &cases, "de", false);
}
