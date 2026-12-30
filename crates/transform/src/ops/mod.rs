//! Execution engine for all eight [`TransformAnalysisSpec`] operations (`docs/implementation/data-tables-and-transforms.md` §5, `docs/planning/calculators-and-quick-stats.md` §4).

use curvebook_math::SafeClamp;
pub mod fraction_of_total;
pub mod math;
pub mod normalize_baseline;
mod normalize_baseline_helpers;
pub mod prune;
pub mod row_stats;
pub mod select;
pub mod transpose;

pub use fraction_of_total::{clopper_pearson_ci, execute_fraction_of_total, wilson_score_ci};
pub use math::{
    MathTransformOp, MathTransformOptions, execute_math_op, execute_math_transform, execute_math_transform_with_options, math_preset_value,
};
pub use normalize_baseline::{
    BaselineKind, execute_normalize, execute_remove_baseline, execute_remove_baseline_kind, execute_remove_baseline_with_options,
};
pub use prune::{PruneMethod, execute_prune};
pub use row_stats::{execute_row_statistics, quantile_type6_sorted};
pub use select::{
    SelectRearrangeOptions, SelectRule, execute_select, execute_select_and_rearrange, execute_select_with_derived, preview_select_and_rearrange,
};
pub use transpose::execute_transpose;

pub use curvebook_doc::enforce_summary_mode_matrix;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, DataSheet, PharmacologyTransformPreset, ResultCell, ResultScalarEntry,
    ResultSheet, ResultTab, ResultTabKind, SimulationMode, TableArchetype, TransformAnalysisSpec,
};
#[cfg(test)]
pub(crate) use curvebook_transform_core::MAX_SUMMARY_FOOTNOTES;
pub use curvebook_transform_core::{TransformContext, TransformOutput};
pub(crate) use curvebook_transform_core::{
    WarningAggregator, bounded_suffixed_str, build_summary_tab, column_display_title, column_title_at, fallback_row_labels, resolve_selected_columns,
    snapshot_calculated_variables, swap_error_bound_cells, validate_parts_of_whole_non_negative,
};

use crate::error::TransformError;
use crate::randomize::{RowSampleConfig, random_sample_rows};
use crate::simulate::{XySimulationSpec, simulate_column_sheet, simulate_contingency_2x2, simulate_xy_sheet_with_report};

/// Execute any [`TransformAnalysisSpec`] against `source` without mutating `source`.
pub fn execute_transform(source: &DataSheet, spec: &TransformAnalysisSpec, ctx: &TransformContext<'_>) -> Result<TransformOutput, TransformError> {
    execute_transform_with_alpha(source, spec, ctx, 0.05)
}

fn execute_transform_with_alpha(
    source: &DataSheet,
    spec: &TransformAnalysisSpec,
    ctx: &TransformContext<'_>,
    ci_alpha: f64,
) -> Result<TransformOutput, TransformError> {
    enforce_summary_mode_matrix(source, &AnalysisKind::Transform(spec.clone()))?;
    match spec {
        TransformAnalysisSpec::Math {
            x_transform,
            y_transform,
            error_propagation,
            pharmacology_preset,
            interchange_xy,
            zero_x_substitute,
            asymmetric_ci_policy,
        } => {
            let x_op = x_transform.map(MathTransformOp::Preset);
            let y_op = y_transform.map(MathTransformOp::Preset);
            let opts = MathTransformOptions {
                pharmacology_preset: *pharmacology_preset,
                interchange_xy: *interchange_xy,
                zero_x_substitute: *zero_x_substitute,
                asymmetric_ci_policy: *asymmetric_ci_policy,
            };
            math::execute_math_transform_with_options_alpha(source, x_op.as_ref(), y_op.as_ref(), *error_propagation, &opts, ctx, ci_alpha)
        }
        TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, per_data_set } => {
            execute_normalize(source, zero_anchor, hundred_anchor, *output_percent, *per_data_set, ctx)
        }
        TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, baseline_kind, retain_unselected_columns } => {
            if let Some(kind) = baseline_kind {
                execute_remove_baseline_with_options(source, kind, *operation, *retain_unselected_columns, ctx)
            } else {
                if baseline_columns.is_empty() {
                    return Err(TransformError::InvalidSpec { message: String::from("baseline_columns must not be empty") });
                }
                let kind = BaselineKind::ColumnsRowWise(baseline_columns.clone());
                execute_remove_baseline_with_options(source, &kind, *operation, *retain_unselected_columns, ctx)
            }
        }
        TransformAnalysisSpec::Transpose { swap_row_and_column_titles } => execute_transpose(source, *swap_row_and_column_titles, ctx),
        TransformAnalysisSpec::PruneRows { every_k_rows, average_window } => {
            let method = if *average_window { PruneMethod::AverageBins(*every_k_rows) } else { PruneMethod::EveryNth(*every_k_rows) };
            execute_prune(source, method, ctx)
        }
        TransformAnalysisSpec::SelectAndTransform {
            filter_formula,
            target_archetype,
            derived_columns,
            complete_rows_only,
            subject_column,
            row_title_column,
            contingency_count_column,
            include_variable_name_prefixes,
            roles,
        } => {
            let mut rules = Vec::new();
            if let Some(formula) = filter_formula
                && !formula.trim().is_empty()
            {
                rules.push(SelectRule::Predicate(formula.clone()));
            }
            let opts = SelectRearrangeOptions {
                complete_rows_only: *complete_rows_only,
                subject_column: *subject_column,
                row_title_column: *row_title_column,
                contingency_count_column: *contingency_count_column,
                include_variable_name_prefixes: *include_variable_name_prefixes,
                roles: roles.clone(),
            };
            execute_select_and_rearrange(source, &rules, derived_columns, *target_archetype, &opts, ctx)
        }
        TransformAnalysisSpec::Simulate { seed, row_count, replicates, x_min, x_max, equation_id, parameters, noise, simulation_mode } => {
            let (id, title) = ctx.derived_ids(source, "simulate", "Simulated");
            match simulation_mode.as_ref().unwrap_or(&SimulationMode::XyCurve) {
                SimulationMode::XyCurve => {
                    let report = simulate_xy_sheet_with_report(
                        &id,
                        &title,
                        *seed,
                        &XySimulationSpec {
                            row_count: *row_count,
                            replicates: *replicates,
                            x_min: *x_min,
                            x_max: *x_max,
                            equation_id,
                            parameters,
                            noise: *noise,
                        },
                    )?;
                    let mut rows = vec![
                        ("Equation", ResultCell::Text(equation_id.clone())),
                        ("Rows", ResultCell::Number { value: *row_count as f64, prefix: None, units: None }),
                        ("Replicates", ResultCell::Number { value: *replicates as f64, prefix: None, units: None }),
                        ("Seed", ResultCell::Text(seed.to_string())),
                    ];
                    if report.skipped_observations > 0 {
                        rows.push((
                            "Skipped observations",
                            ResultCell::Number { value: report.skipped_observations as f64, prefix: None, units: None },
                        ));
                    }
                    let summary_tab = build_summary_tab("Simulation summary", rows, report.warnings.clone());
                    Ok(TransformOutput { data_sheet: report.sheet, summary_tab, scalars: Vec::new(), warnings: report.warnings })
                }
                SimulationMode::Contingency2x2(cspec) => {
                    let data_sheet = simulate_contingency_2x2(&id, &title, *seed, cspec)?;
                    let summary_tab = build_summary_tab(
                        "Contingency simulation summary",
                        vec![("Design", ResultCell::Text(format!("{:?}", cspec.design))), ("Seed", ResultCell::Text(seed.to_string()))],
                        Vec::new(),
                    );
                    Ok(TransformOutput { data_sheet, summary_tab, scalars: Vec::new(), warnings: Vec::new() })
                }
                SimulationMode::Column(col_spec) => {
                    let n_cols = col_spec.column_means.len().max(col_spec.hooked_means.len());
                    let mut resolved = Vec::with_capacity(n_cols);
                    for i in 0..n_cols {
                        if let Some(Some(hook)) = col_spec.hooked_means.get(i) {
                            resolved.push(ctx.resolve_hook(hook, source)?);
                        } else if let Some(&m) = col_spec.column_means.get(i) {
                            resolved.push(m);
                        } else {
                            return Err(TransformError::InvalidSpec {
                                message: format!("column mean[{i}] missing and no hooked_means entry provided"),
                            });
                        }
                    }
                    let data_sheet = simulate_column_sheet(&id, &title, *seed, *row_count, col_spec, Some(&resolved))?;
                    let summary_tab = build_summary_tab(
                        "Column simulation summary",
                        vec![
                            ("Columns", ResultCell::Number { value: resolved.len() as f64, prefix: None, units: None }),
                            ("Rows", ResultCell::Number { value: *row_count as f64, prefix: None, units: None }),
                            ("Within SD", ResultCell::Number { value: col_spec.within_sd, prefix: None, units: None }),
                            ("Seed", ResultCell::Text(seed.to_string())),
                        ],
                        Vec::new(),
                    );
                    Ok(TransformOutput { data_sheet, summary_tab, scalars: Vec::new(), warnings: Vec::new() })
                }
            }
        }
        TransformAnalysisSpec::RandomSample { seed, sample_size, stratify_column, proportional_allocation } => {
            let (id, title) = ctx.derived_ids(source, "sample", "Random sample");
            let population_size = source.archetype.row_count();
            let config = RowSampleConfig {
                seed: *seed,
                sample_size: *sample_size,
                stratify_column: *stratify_column,
                proportional_allocation: *proportional_allocation,
                output_id: Some(id),
                output_title: Some(title),
            };
            let data_sheet = random_sample_rows(source, &config)?;
            let stratify_label = stratify_column
                .map_or_else(|| String::from("None"), |c| column_title_at(&source.archetype, c).map_or_else(|| format!("Column {c}"), str::to_owned));
            let summary_tab = build_summary_tab(
                "Random sample summary",
                vec![
                    ("Sample size", ResultCell::Number { value: *sample_size as f64, prefix: None, units: None }),
                    ("Population size", ResultCell::Number { value: population_size as f64, prefix: None, units: None }),
                    ("Seed", ResultCell::Text(seed.to_string())),
                    ("Stratify column", ResultCell::Text(stratify_label)),
                    ("Proportional allocation", ResultCell::Boolean(*proportional_allocation)),
                ],
                Vec::new(),
            );
            let mut scalars = vec![
                ResultScalarEntry { key: String::from("sample_size"), data_set_index: None, value: *sample_size as f64, units: None },
                ResultScalarEntry { key: String::from("population_size"), data_set_index: None, value: population_size as f64, units: None },
            ];
            if *seed <= (1_u64 << 53) {
                #[allow(clippy::cast_precision_loss)]
                scalars.push(ResultScalarEntry { key: String::from("seed"), data_set_index: None, value: *seed as f64, units: None });
            }
            Ok(TransformOutput { data_sheet, summary_tab, scalars, warnings: Vec::new() })
        }
    }
}

/// Execute an [`AnalysisSpec`] whose kind is [`AnalysisKind::Transform`],
/// [`AnalysisKind::FitSplineLowess`], or [`AnalysisKind::AreaUnderCurve`] and populate a [`ResultSheet`].
pub fn execute_analysis_transform(source: &DataSheet, analysis: &AnalysisSpec, ctx: &TransformContext<'_>) -> Result<ResultSheet, TransformError> {
    execute_analysis_transform_cancellable(source, analysis, ctx, None)
}

/// Execute an [`AnalysisSpec`] handled by `curvebook-transform` with cooperative cancellation
/// via `cancelled`.
pub fn execute_analysis_transform_cancellable(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    ctx: &TransformContext<'_>,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<ResultSheet, TransformError> {
    crate::sheet_helpers::check_cancelled(cancelled)?;
    if matches!(
        analysis.kind,
        AnalysisKind::Transform(_)
            | AnalysisKind::FitSplineLowess(_)
            | AnalysisKind::AreaUnderCurve(_)
            | AnalysisKind::RowStatistics(_)
            | AnalysisKind::FractionOfTotal(_)
            | AnalysisKind::CurveCalculus(_)
    ) {
        enforce_summary_mode_matrix(source, &analysis.kind)?;
    }
    match &analysis.kind {
        AnalysisKind::Transform(spec) => {
            let mut local_ctx = ctx.clone();
            if local_ctx.selected_data_sets.is_empty() && !analysis.selected_data_sets.is_empty() {
                local_ctx.selected_data_sets = analysis.selected_data_sets.clone();
            }
            let output = execute_transform_with_alpha(source, spec, &local_ctx, analysis.confidence_level.alpha())?;
            let mut sheet = output.into_result_sheet(analysis.clone())?;
            if let TransformAnalysisSpec::Math {
                pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
                x_transform,
                y_transform,
                interchange_xy,
                ..
            } = spec
            {
                if x_transform.is_none() && y_transform.is_none() && !interchange_xy {
                    append_lineweaver_burk_diagnostics(&mut sheet, &local_ctx.selected_data_sets);
                } else if let Some(tab) = sheet.tabs.first_mut() {
                    tab.footnotes.push(String::from(
                        "Lineweaver-Burk 1/v vs 1/S regression diagnostics omitted because additional X/Y transforms or axis interchange modified the double-reciprocal coordinates.",
                    ));
                }
            }
            Ok(sheet)
        }
        AnalysisKind::FitSplineLowess(spec) => crate::spline::execute_spline_lowess_cancellable(source, analysis, spec, cancelled),
        AnalysisKind::AreaUnderCurve(spec) => crate::curve::execute_area_under_curve(source, analysis, spec),
        AnalysisKind::RowStatistics(spec) => execute_row_statistics(source, analysis, spec, ctx),
        AnalysisKind::FractionOfTotal(spec) => execute_fraction_of_total(source, analysis, spec, ctx),
        AnalysisKind::CurveCalculus(spec) => crate::curve::execute_curve_calculus_cancellable(source, analysis, spec, ctx, cancelled),
        _ => Err(TransformError::InvalidSpec {
            message: format!("analysis `{}` is not a supported transform analysis specification", analysis.effective_title()),
        }),
    }
}

/// Append unweighted double-reciprocal OLS diagnostics and a prominent error-distortion caution to a
/// Lineweaver–Burk transform `ResultSheet` (Lineweaver & Burk 1934; Cornish-Bowden 2012).
fn append_lineweaver_burk_diagnostics(sheet: &mut ResultSheet, selected_data_sets: &[usize]) {
    let Some(TableArchetype::Xy(xy)) = sheet.analyzable_data.as_ref().map(|d| &d.archetype) else {
        return;
    };
    let active_cols: Vec<usize> = if selected_data_sets.is_empty() {
        (0..xy.data_sets.len()).collect()
    } else {
        selected_data_sets.iter().copied().filter(|&c| c < xy.data_sets.len()).collect()
    };

    let mut row_labels = Vec::with_capacity(active_cols.len());
    let mut rows = Vec::with_capacity(active_cols.len());
    for &c in &active_cols {
        let Some(ds) = xy.data_sets.get(c) else {
            continue;
        };
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for r in 0..xy.row_count() {
            let Some(xv) = xy.x_summary_at(r).ok().flatten().filter(|v| v.is_finite()) else {
                continue;
            };
            let Some(subs) = ds.cells.get(r) else {
                continue;
            };
            if xy.y_subcolumn_mode.is_pre_summarized() || xy.y_subcolumn_mode == curvebook_doc::SubcolumnMode::Single {
                if let Some(yv) = subs.first().and_then(Cell::active_number).filter(|v| v.is_finite()) {
                    xs.push(xv);
                    ys.push(yv);
                }
            } else {
                for cell in subs {
                    if let Some(yv) = cell.active_number().filter(|v| v.is_finite()) {
                        xs.push(xv);
                        ys.push(yv);
                    }
                }
            }
        }
        let n = xs.len();
        let (slope, intercept, r_sq, app_vmax, app_km) = if n >= 2 {
            let mx_scale = xs.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            let my_scale = ys.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            let nf = n as f64;
            let mx = if mx_scale == 0.0 { 0.0 } else { mx_scale * (curvebook_math::sum::sum_iter(xs.iter().map(|&x| x / mx_scale)) / nf) };
            let my = if my_scale == 0.0 { 0.0 } else { my_scale * (curvebook_math::sum::sum_iter(ys.iter().map(|&y| y / my_scale)) / nf) };
            let x_scale = xs.iter().map(|&x| (x - mx).abs()).fold(0.0_f64, f64::max);
            let y_scale = ys.iter().map(|&y| (y - my).abs()).fold(0.0_f64, f64::max);
            if x_scale > 0.0 && x_scale.is_finite() && y_scale.is_finite() {
                let mut sxx = curvebook_math::sum::NeumaierSum::new();
                let mut sxy = curvebook_math::sum::NeumaierSum::new();
                let mut syy = curvebook_math::sum::NeumaierSum::new();
                for (&x, &y) in xs.iter().zip(ys.iter()) {
                    let u = (x - mx) / x_scale;
                    let v = if y_scale > 0.0 { (y - my) / y_scale } else { 0.0 };
                    sxx.add(u * u);
                    sxy.add(u * v);
                    syy.add(v * v);
                }
                let sxx_v = sxx.total();
                let sxy_v = sxy.total();
                let syy_v = syy.total();
                if sxx_v > 0.0 && sxx_v.is_finite() {
                    let b = if y_scale == 0.0 { 0.0 } else { (sxy_v / sxx_v) * (y_scale / x_scale) };
                    let a = my - b * mx;
                    let r2 = if y_scale == 0.0 || syy_v <= 0.0 {
                        // Constant 1/Y: there is no variation to explain.
                        None
                    } else {
                        let r = sxy_v / (sxx_v.sqrt() * syy_v.sqrt());
                        Some((r * r).clamp_or_lo(0.0, 1.0))
                    };
                    let vmax = (a.is_finite() && a != 0.0).then_some(1.0 / a).filter(|v| v.is_finite());
                    let km = (a.is_finite() && a != 0.0 && b.is_finite()).then_some(b / a).filter(|v| v.is_finite());
                    (b.is_finite().then_some(b), a.is_finite().then_some(a), r2, vmax, km)
                } else {
                    (None, None, None, None, None)
                }
            } else {
                (None, None, None, None, None)
            }
        } else {
            (None, None, None, None, None)
        };
        let opt_cell = |v: Option<f64>| match v.filter(|x| x.is_finite()) {
            Some(val) => ResultCell::Number { value: val, prefix: None, units: None },
            None => ResultCell::Empty,
        };
        row_labels.push(ds.title.clone());
        rows.push(vec![
            ResultCell::Number { value: n as f64, prefix: None, units: None },
            opt_cell(slope),
            opt_cell(intercept),
            opt_cell(r_sq),
            opt_cell(app_vmax),
            opt_cell(app_km),
        ]);
        if let Some(b) = slope.filter(|v| v.is_finite()) {
            sheet.scalars.push(ResultScalarEntry { key: String::from("Lineweaver-Burk slope"), data_set_index: Some(c), value: b, units: None });
        }
        if let Some(a) = intercept.filter(|v| v.is_finite()) {
            sheet.scalars.push(ResultScalarEntry {
                key: String::from("Lineweaver-Burk Y-intercept"),
                data_set_index: Some(c),
                value: a,
                units: None,
            });
        }
        if let Some(r2) = r_sq.filter(|v| v.is_finite()) {
            sheet.scalars.push(ResultScalarEntry { key: String::from("Lineweaver-Burk R squared"), data_set_index: Some(c), value: r2, units: None });
        }
        if let Some(vmax) = app_vmax.filter(|v| v.is_finite()) {
            sheet.scalars.push(ResultScalarEntry { key: String::from("Apparent Vmax"), data_set_index: Some(c), value: vmax, units: None });
        }
        if let Some(km) = app_km.filter(|v| v.is_finite()) {
            sheet.scalars.push(ResultScalarEntry { key: String::from("Apparent Km"), data_set_index: Some(c), value: km, units: None });
        }
    }

    sheet.tabs.push(ResultTab {
        id: String::from("lineweaver-burk-summary"),
        title: String::from("Lineweaver-Burk double-reciprocal linear diagnostics (1/Y vs 1/X)"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![
            String::from("Finite pairs (n)"),
            String::from("Slope (Km / Vmax)"),
            String::from("Y-intercept (1 / Vmax)"),
            String::from("R squared"),
            String::from("Apparent Vmax"),
            String::from("Apparent Km"),
        ],
        row_labels,
        rows,
        footnotes: vec![String::from(
            "Warning (Lineweaver & Burk 1934; Cornish-Bowden 2012): Taking reciprocals (1/X, 1/Y) distorts experimental error structure and disproportionately weights small-concentration observations. Use nonlinear Michaelis-Menten regression on untransformed (X, Y) data for parameter estimation; use Lineweaver-Burk plots for visual inspection only.",
        )],
    });
    sheet.checklist.push(ChecklistItem {
        assumption: String::from("Lineweaver-Burk reciprocal error distortion"),
        status: ChecklistStatus::Warn,
        diagnostic_metric: Some(String::from("Unweighted double-reciprocal (1/X, 1/Y) transform")),
        explanation: String::from(
            "Unweighted linear regression on (1/X, 1/Y) severely amplifies measurement noise at small substrate concentrations and yields biased Vmax/Km estimates. Fit nonlinear Michaelis-Menten regression to the raw (X, Y) data for parameter estimation, and reserve the Lineweaver-Burk plot for visual diagnostics.",
        ),
        remediation: None,
    });
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{DataSheet, TableArchetype};

    use super::TransformContext;

    #[test]
    fn lineweaver_burk_guards_zeros_labels_axes_and_emits_distortion_diagnostics() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, ErrorPropagationMode, PharmacologyTransformPreset, SheetId, SubcolumnMode,
            TransformAnalysisSpec, XyTable,
        };

        // Exact Michaelis-Menten curve: Vmax = 100, Km = 2 => v = 100 * S / (2 + S), plus S = 0 row.
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5)?;
        xy.x_title = String::from("[S]");
        xy.data_sets[0].title = String::from("Velocity");
        let s_vals = [0.0, 1.0, 2.0, 4.0, 8.0];
        for (r, &s) in s_vals.iter().enumerate() {
            xy.set_x_cell(r, Cell::number(s))?;
            let v = if s == 0.0 { 0.0 } else { 100.0 * s / (2.0 + s) };
            xy.data_sets[0].cells[r][0] = Cell::number(v);
        }
        let sheet = DataSheet::new(SheetId::new("xy-lb"), "Enzyme Kinetics", TableArchetype::Xy(xy))?;
        let spec = AnalysisSpec::new(
            SheetId::new("res-lb"),
            SheetId::new("xy-lb"),
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                x_transform: None,
                y_transform: None,
                error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
                pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
                interchange_xy: false,
                zero_x_substitute: None,
                asymmetric_ci_policy: Default::default(),
            }),
        )?;
        let rs = super::execute_analysis_transform(&sheet, &spec, &TransformContext::default())?;
        let derived = rs.analyzable_data.as_ref().ok_or("missing derived XY table")?;
        let TableArchetype::Xy(out_xy) = &derived.archetype else {
            return Err("expected XY".into());
        };
        assert_eq!(out_xy.x_title, "1 / [S]");
        // Row 0 (S=0, v=0) must be blanked cleanly (never Inf/NaN).
        assert!(out_xy.x_summary_at(0)?.is_none());
        assert!(out_xy.data_sets[0].cells[0][0].active_number().is_none());
        // Exact apparent Vmax = 100, Km = 2 on noiseless Michaelis-Menten data.
        assert!((rs.lookup_scalar("Apparent Vmax", Some(0)).ok_or("vmax")? - 100.0).abs() < 1e-10);
        assert!((rs.lookup_scalar("Apparent Km", Some(0)).ok_or("km")? - 2.0).abs() < 1e-10);
        assert!((rs.lookup_scalar("Lineweaver-Burk R squared", Some(0)).ok_or("r2")? - 1.0).abs() < 1e-12);
        assert!(rs.tabs.iter().any(|t| t.id == "lineweaver-burk-summary"));
        assert!(rs.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("distortion")));
        Ok(())
    }

    #[test]
    fn lineweaver_burk_diagnostics_handle_high_vmax_and_extreme_substrate_scale() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, Cell, ErrorPropagationMode, PharmacologyTransformPreset, SheetId, SubcolumnMode, TransformAnalysisSpec,
            XyTable,
        };

        // (a): High-velocity kinetics (Vmax = 1e18 -> intercept a = 1e-18 < 1e-15) must report finite Vmax & Km.
        let mut xy_hi = XyTable::new(SubcolumnMode::Single, 1, 4)?;
        for (r, s) in [1.0_f64, 2.0, 4.0, 8.0].into_iter().enumerate() {
            xy_hi.set_x_cell(r, Cell::number(s))?;
            xy_hi.data_sets[0].cells[r][0] = Cell::number(1e18 * s / (2.0 + s));
        }
        let sh_hi = DataSheet::new(SheetId::new("xy-lb-hi"), "High Vmax", TableArchetype::Xy(xy_hi))?;
        let spec_hi = AnalysisSpec::new(
            SheetId::new("res-lb-hi"),
            SheetId::new("xy-lb-hi"),
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                x_transform: None,
                y_transform: None,
                error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
                pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
                interchange_xy: false,
                zero_x_substitute: None,
                asymmetric_ci_policy: Default::default(),
            }),
        )?;
        let rs_hi = super::execute_analysis_transform(&sh_hi, &spec_hi, &TransformContext::default())?;
        let vmax = rs_hi.lookup_scalar("Apparent Vmax", Some(0)).ok_or("missing Vmax for 1e18")?;
        let km = rs_hi.lookup_scalar("Apparent Km", Some(0)).ok_or("missing Km for 1e18")?;
        assert!((vmax - 1e18).abs() <= 1e-10 * 1e18, "got vmax={vmax:e}");
        assert!((km - 2.0).abs() <= 1e-10, "got km={km:e}");

        // (b): Tiny substrate S ~ 1e-160 (1/S ~ 1e160 -> unscaled dx*dx overflows) must yield R^2 = 1.0, not 0.0.
        let mut xy_tiny = XyTable::new(SubcolumnMode::Single, 1, 4)?;
        for (r, s) in [1e-160_f64, 2e-160, 4e-160, 8e-160].into_iter().enumerate() {
            xy_tiny.set_x_cell(r, Cell::number(s))?;
            xy_tiny.data_sets[0].cells[r][0] = Cell::number(100.0 * s / (2e-160 + s));
        }
        let sh_tiny = DataSheet::new(SheetId::new("xy-lb-tiny"), "Tiny S", TableArchetype::Xy(xy_tiny))?;
        let spec_tiny = AnalysisSpec::new(
            SheetId::new("res-lb-tiny"),
            SheetId::new("xy-lb-tiny"),
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                x_transform: None,
                y_transform: None,
                error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
                pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
                interchange_xy: false,
                zero_x_substitute: None,
                asymmetric_ci_policy: Default::default(),
            }),
        )?;
        let rs_tiny = super::execute_analysis_transform(&sh_tiny, &spec_tiny, &TransformContext::default())?;
        let r2 = rs_tiny.lookup_scalar("Lineweaver-Burk R squared", Some(0)).ok_or("missing r2")?;
        assert!((r2 - 1.0).abs() < 1e-12, "expected R^2 = 1.0 at S~1e-160, got {r2}");
        Ok(())
    }
}
