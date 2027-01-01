//! Non-nonlinear regression, curve calculus, spline/LOWESS, AUC, linear/Deming, simple logistic,
//! and theoretical distribution plot narratives.

use curvebook_doc::{
    AreaUnderCurveSpec, AucBaseline, CurveCalculusOp, CurveCalculusSpec, DistributionTailShade, LinearRegressionSpec, ReplicateFitMode, ResultSheet,
    SimpleLogisticSpec, SplineLowessMethod, SplineLowessSpec, TheoreticalDistributionFamily, TheoreticalDistributionSpec,
};

use super::super::{ReportBlock, format_exact_float, plain, plain_para};
use super::opt_bound_str;

pub(crate) fn describe_curve_calculus(s: &CurveCalculusSpec) -> Vec<ReportBlock> {
    let op_desc = match s.operation {
        CurveCalculusOp::FirstDerivative => {
            String::from("first numerical differentiation (dY/dX) using centered/endpoint finite differences along sorted X coordinates")
        }
        CurveCalculusOp::SecondDerivative => String::from("second numerical differentiation (d^2Y/dX^2) along sorted X coordinates"),
        CurveCalculusOp::CumulativeIntegral { baseline } => {
            format!("cumulative trapezoidal integration above horizontal baseline Y = {} along sorted X coordinates", format_exact_float(baseline))
        }
        CurveCalculusOp::SmoothSavitzkyGolay { window, order } => {
            format!("Savitzky-Golay (1964) local polynomial smoothing (window = {window} points, polynomial order = {order})")
        }
        CurveCalculusOp::SmoothMovingAverage { window } => format!("centered unweighted moving-average smoothing (window = {window} points)"),
        CurveCalculusOp::SmoothLowess { span, robustness_iters } => format!(
            "Cleveland (1979) LOWESS local linear smoothing (span fraction = {}, {} Tukey bisquare robustness iteration(s))",
            format_exact_float(span),
            robustness_iters
        ),
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "XY curve calculus applied {op_desc} independently to each selected series, exposing an analyzable output table for downstream analyses."
    ))])]
}

pub(crate) fn describe_spline_lowess(s: &SplineLowessSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    let up_to_date = res.is_computed_readable();
    let eff_df_opt = up_to_date.then(|| res.lookup_scalar("effective_df", None)).flatten().filter(|v| v.is_finite());
    let eff_lam_opt = up_to_date.then(|| res.lookup_scalar("smoothing_lambda", None)).flatten().filter(|v| v.is_finite());
    let eff_segs_opt = up_to_date.then(|| res.lookup_scalar("segments", None)).flatten().filter(|v| v.is_finite() && *v >= 1.0).map(|v| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            v.round() as usize
        }
    });
    let lowess_n_opt = up_to_date.then(|| res.lookup_scalar("n_points", None)).flatten().filter(|v| v.is_finite() && *v >= 1.0).map(|v| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            v.round() as usize
        }
    });

    let method_text = match s.method {
        SplineLowessMethod::NaturalCubicSpline => String::from(
            "A natural cubic spline (de Boor 1978; C^2 piecewise cubic with zero endpoint second derivatives S''(X_min) = S''(X_max) = 0) was fitted through the sorted distinct (X, mean Y) knots.",
        ),
        SplineLowessMethod::AkimaSubspline => String::from(
            "An Akima subspline (Akima 1970; C^1 piecewise cubic using five-point secant slope weighting to suppress overshoot around sharp transitions) was fitted through the sorted distinct (X, mean Y) knots.",
        ),
        SplineLowessMethod::SmoothingSpline => {
            let req_param = if let Some(df) = s.smoothing_df {
                format!(" with target effective degrees of freedom df = {df:.3}")
            } else if let Some(knots) = s.smoothing_knots {
                format!(" parameterized by {knots} effective knots")
            } else {
                String::from(" with automatic effective degrees of freedom")
            };
            let achieved_note = match (eff_df_opt, eff_lam_opt) {
                (Some(df), Some(0.0)) => format!(" (achieved df = {df:.3}; exact interpolating cubic spline limit, lambda = 0)"),
                (Some(df), _) if df <= 2.0 + 1e-6 => format!(" (achieved df = {df:.3}; weighted linear regression limit)"),
                (Some(df), _) => {
                    let req_df = s.smoothing_df.or_else(|| s.smoothing_knots.map(|k| k as f64));
                    if req_df.is_some_and(|r| (r - df).abs() > 0.05) {
                        format!(" (achieved df = {df:.3} after clamping to distinct knot count)")
                    } else {
                        String::new()
                    }
                }
                _ => String::new(),
            };
            format!(
                "A penalized cubic smoothing spline (Reinsch 1967; Hutchinson & de Hoog 1985) minimizing weighted RSS plus curvature penalty was fitted{req_param}{achieved_note}."
            )
        }
        SplineLowessMethod::Lowess => {
            let frac = s.effective_lowess_fraction();
            let preset_note = if s.lowess_fraction.is_some() {
                format!("custom span fraction f = {frac:.3}")
            } else {
                format!("{} preset (f = {frac:.2})", s.lowess_preset.label())
            };
            let delta_note = if let Some(n) = lowess_n_opt {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let q = ((frac * (n as f64)).ceil() as usize).max(2).min(n);
                if n > 200 && n.saturating_mul(q) > 500_000 { ", using Cleveland's delta-anchor linear interpolation for large N" } else { "" }
            } else {
                ""
            };
            let seg_clause = match eff_segs_opt {
                Some(seg) if seg >= SplineLowessSpec::MAX_SEGMENTS => {
                    format!(", sampled onto {seg} polyline vertices (capped at the {} vertex ceiling)", SplineLowessSpec::MAX_SEGMENTS)
                }
                Some(seg) => format!(", sampled onto {seg} polyline vertices"),
                None => String::from(", enforcing at least 4 * N sampled polyline vertices (up to the segment ceiling)"),
            };
            format!(
                "Cleveland (1979) LOWESS tricube-weighted local linear regression was fitted using the {preset_note} and {} Tukey bisquare robustness pass(es){delta_note}{seg_clause}.",
                s.lowess_robustness_iters
            )
        }
        SplineLowessMethod::PointToPoint => String::from(
            "A dense data-space piecewise-linear point-to-point curve was resampled onto polyline vertices (preserving linear data-space trajectories on logarithmic axes).",
        ),
    };
    let mut extras = Vec::new();
    match eff_segs_opt {
        Some(seg) if seg != s.segment_count => {
            extras.push(format!("Curve overlay resolution used {seg} vertices (configured target: {}).", s.segment_count));
        }
        _ => extras.push(format!("Curve overlay resolution was configured to {} vertices.", s.segment_count)),
    }
    match (s.plot_x_min, s.plot_x_max) {
        (Some(lo), Some(hi)) => {
            extras.push(format!("The curve was evaluated over custom X bounds [{}, {}].", format_exact_float(lo), format_exact_float(hi)))
        }
        (Some(lo), None) => extras.push(format!("The curve was evaluated starting at custom X bound {}.", format_exact_float(lo))),
        (None, Some(hi)) => extras.push(format!("The curve was evaluated up to custom X bound {}.", format_exact_float(hi))),
        (None, None) => {}
    }
    if s.emit_curve_coordinates_tab {
        extras.push(String::from("Sampled (X, Y) curve coordinates were emitted as an auxiliary result tab."));
    }
    if s.interpolate_unknowns {
        extras.push(String::from(
            "Nonparametric standard-curve interpolation evaluated S(X) for (X, blank Y) rows and solved S(X) = Y for (blank X, Y) rows.",
        ));
    }
    vec![ReportBlock::Paragraph(vec![plain(format!("{method_text} {}", extras.join(" ")))])]
}

pub(crate) fn describe_area_under_curve(s: &AreaUnderCurveSpec, res: &ResultSheet, source_ds: Option<&curvebook_doc::DataSheet>) -> Vec<ReportBlock> {
    let baseline_text = match s.baseline {
        AucBaseline::Fixed { value } => format!("a fixed horizontal reference baseline at Y = {}", format_exact_float(value)),
        AucBaseline::FirstPoint => String::from(
            "a per-series first-point baseline evaluated at the start of the active integration window (linearly interpolated when clipped)",
        ),
    };
    let window_text = match (s.x_min, s.x_max) {
        (Some(lo), Some(hi)) => format!(
            "partial integration window [{}, {}] with exact linear interpolation at clipped boundaries",
            format_exact_float(lo),
            format_exact_float(hi)
        ),
        (Some(lo), None) => format!(
            "one-sided integration window starting at X = {} (linearly interpolated when between sampled knots) through each series's final finite X",
            format_exact_float(lo)
        ),
        (None, Some(hi)) => format!(
            "one-sided integration window from each series's first finite X through X = {} (linearly interpolated when between sampled knots)",
            format_exact_float(hi)
        ),
        (None, None) => String::from("the full observed finite X span of each series"),
    };
    let conf_pct = format_exact_float(res.analysis.confidence_level.percent());
    let mode_text = match s.effective_replicate_mode() {
        curvebook_doc::AucReplicateMode::IndependentCohortsBailer => String::from(
            "Replicate time-point means were integrated across rows; because independent time-point cohorts/subjects were declared, analytical Bailer (1988) standard errors of signed net AUC were computed from exact linear-functional knot weights whenever every contributing knot carried a finite point SE (n >= 2).",
        ),
        curvebook_doc::AucReplicateMode::RowMeanOnly => String::from(
            "Replicate time-point means were integrated across rows without a Bailer (1988) net-area standard error (row-mean-only mode), because longitudinal/repeated-measures time points violate the independent-cohort assumption.",
        ),
        curvebook_doc::AucReplicateMode::PerSubject => {
            let mut extra = String::new();
            if res.is_computed_readable() {
                let omitted_total: usize = res.scalars.iter().filter(|sc| sc.key == "OmittedSubjects").map(|sc| sc.value.round() as usize).sum();
                let bridged_total: usize =
                    res.scalars.iter().filter(|sc| sc.key == "BridgedMissingTimepoints").map(|sc| sc.value.round() as usize).sum();
                if omitted_total > 0 {
                    extra.push_str(&format!(
                        " Across the analyzed datasets, {omitted_total} subject(s) missing the integration endpoints were excluded from the comparable summaries."
                    ));
                }
                if bridged_total > 0 {
                    extra.push_str(&format!(
                        " A total of {bridged_total} interior missing timepoint(s) were linearly bridged between adjacent active observations."
                    ));
                }
            }
            format!(
                "Each replicate subcolumn was integrated independently as an individual longitudinal subject trajectory (Matthews et al., 1990), summarizing each dataset by subject count, mean net AUC, between-subject SD, SEM, and exact Student-t {conf_pct}% confidence interval while linearly bridging interior missing timepoints and excluding subjects missing the integration endpoints.{extra}"
            )
        }
    };
    let mut peak_filters = Vec::new();
    if s.min_peak_height > 0.0 {
        peak_filters.push(format!("minimum height above baseline >= {}", format_exact_float(s.min_peak_height)));
    }
    if s.min_area_fraction > 0.0 {
        peak_filters.push(format!("minimum positive area fraction >= {}", format_exact_float(s.min_area_fraction)));
    }
    let peak_text = if s.effective_replicate_mode() == curvebook_doc::AucReplicateMode::PerSubject {
        String::from("Per-subject net AUCs were emitted as an analyzable Column output for downstream group comparisons.")
    } else if peak_filters.is_empty() {
        String::from("All baseline-crossing peaks within the effective integration window were retained.")
    } else {
        format!("Peaks within the effective integration window were filtered by {}.", peak_filters.join(" and "))
    };
    let tied_x_note = if res.is_computed_readable() {
        let total_tied: usize = res.scalars.iter().filter(|sc| sc.key == "RepeatedXValuesAveraged").map(|sc| sc.value.round() as usize).sum();
        if total_tied > 0 {
            let sub_mode = source_ds.and_then(|ds| ds.archetype.primary_subcolumn_mode());
            let rule = match sub_mode {
                Some(m) if m.is_pre_summarized() && m.supports_parametric_moments() => {
                    "sample-size-weighted pooling of summary Y values (using entered N) at each distinct sorted X"
                }
                Some(m) if m.is_pre_summarized() => {
                    "unweighted arithmetic mean of summary Y values (no N subcolumn supplied) at each distinct sorted X"
                }
                Some(curvebook_doc::SubcolumnMode::RawReplicates(_)) => "arithmetic mean across all replicate Y values at each distinct sorted X",
                _ => "arithmetic mean of Y at each distinct sorted X",
            };
            format!(" Repeated/tied X values were handled by {rule} before trapezoidal integration ({total_tied} duplicate X row(s) averaged).")
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Area under the curve (AUC) was computed by the linear trapezoidal rule (Yeh & Kwan 1978) over {window_text}, using {baseline_text} and linear bridging across interior missing or excluded observations. {mode_text}{tied_x_note} {peak_text}"
    ))])]
}

#[derive(Default)]
struct DemingRepeatabilityParams {
    sd_x: Option<f64>,
    sd_y: Option<f64>,
    lambda: Option<f64>,
}

pub(crate) fn describe_linear_regression(
    s: &LinearRegressionSpec,
    res: &ResultSheet,
    source_ds: Option<&curvebook_doc::DataSheet>,
) -> Vec<ReportBlock> {
    let range = s.x_range_filter.filter(|(lo, hi)| lo.is_some() || hi.is_some()).map_or_else(String::new, |(lo, hi)| {
        format!(" The fit included observations within X bounds [{}, {}].", opt_bound_str(lo), opt_bound_str(hi))
    });
    let plot_bounds = match (s.plot_x_min, s.plot_x_max) {
        (Some(lo), Some(hi)) => format!(" The fitted curve was plotted over custom X bounds [{lo}, {hi}]."),
        (Some(lo), None) => format!(" The fitted curve was plotted starting at custom X bound {lo}."),
        (None, Some(hi)) => format!(" The fitted curve was plotted up to custom X bound {hi}."),
        (None, None) => String::new(),
    };
    if s.deming_model_ii {
        let error_desc = if s.deming_error_from_duplicates {
            let base = "with measurement-error SDs estimated from duplicate replicate pairs via Dahlberg's repeatability formula (Dahlberg 1940; Linnet 1990; Bland & Altman 1996";
            if res.is_computed_readable() {
                // CB-1531: Group repeatability scalars by data_set_index so multi-dataset Deming
                // fits never attribute the first dataset's SD_X, SD_Y, and lambda to all datasets.
                let mut per_ds: std::collections::BTreeMap<Option<usize>, DemingRepeatabilityParams> = std::collections::BTreeMap::new();
                for sc in &res.scalars {
                    match sc.key.as_str() {
                        "DemingRepeatabilitySdX" => per_ds.entry(sc.data_set_index).or_default().sd_x = Some(sc.value),
                        "DemingRepeatabilitySdY" => per_ds.entry(sc.data_set_index).or_default().sd_y = Some(sc.value),
                        "DemingLambda" => per_ds.entry(sc.data_set_index).or_default().lambda = Some(sc.value),
                        _ => {}
                    }
                }
                let complete: Vec<(Option<usize>, f64, f64, f64)> =
                    per_ds.into_iter().filter_map(|(ds_idx, p)| Some((ds_idx, p.sd_x?, p.sd_y?, p.lambda?))).collect();
                match complete.as_slice() {
                    [(_, sx, sy, l)] => format!(
                        "{base}; SD_X = {}, SD_Y = {}, lambda = {})",
                        format_exact_float(*sx),
                        format_exact_float(*sy),
                        format_exact_float(*l)
                    ),
                    many if many.len() >= 2 && many.len() <= 4 => {
                        let parts: Vec<String> = many
                            .iter()
                            .enumerate()
                            .map(|(i, (ds_idx, sx, sy, l))| {
                                let label = ds_idx.map_or_else(|| format!("data set {}", i + 1), |idx| format!("data set {}", idx + 1));
                                format!(
                                    "{label}: SD_X = {}, SD_Y = {}, lambda = {}",
                                    format_exact_float(*sx),
                                    format_exact_float(*sy),
                                    format_exact_float(*l)
                                )
                            })
                            .collect();
                        format!("{base}; per data set: {})", parts.join("; "))
                    }
                    many if many.len() > 4 => format!("{base}; estimated separately per data set—see results table for SD_X, SD_Y, and lambda)"),
                    _ => format!("{base})"),
                }
            } else {
                format!("{base})")
            }
        } else {
            match s.deming_error {
                curvebook_doc::DemingErrorSpec::EqualError => String::from("assuming equal X and Y error variances (lambda = 1)"),
                curvebook_doc::DemingErrorSpec::StandardDeviations { sd_x, sd_y } => {
                    format!("with specified error SDs (SD_X = {sd_x}, SD_Y = {sd_y})")
                }
                curvebook_doc::DemingErrorSpec::VarianceRatio { lambda } => format!("with error variance ratio lambda = {lambda}"),
            }
        };
        let extend_str = if s.extend_line_to_x_intercept { " Enabled outputs: fitted line extended to X-intercept." } else { "" };
        return vec![ReportBlock::Paragraph(vec![plain(format!(
            "Model II Deming linear regression was fitted {error_desc} to account for measurement error in both X and Y variables, with standard errors and confidence intervals computed by leave-one-out jackknife resampling.{extend_str}{range}{plot_bounds}"
        ))])];
    }
    let fixed_pt = s.effective_fixed_point();
    let forced_origin = fixed_pt == Some((0.0, 0.0));
    let non_origin_fixed = fixed_pt.is_some() && !forced_origin;
    let constraint = match fixed_pt {
        Some((0.0, 0.0)) => String::from("constrained through the origin (Y = Slope * X)"),
        Some((x0, y0)) => format!("constrained through fixed point ({x0}, {y0}) (Y - {y0} = Slope * (X - {x0}))"),
        None => String::from("with free Y-intercept (Y = Slope * X + YIntercept)"),
    };
    let cb_label =
        if s.working_hotelling_bands { "Working-Hotelling (1929) simultaneous confidence bands" } else { "pointwise Student-t confidence bands" };
    let std_add_label = if forced_origin {
        "standard-addition concentration (undefined when constrained through the origin)"
    } else {
        "standard-addition unknown concentration (-X-intercept) with Fieller CI"
    };
    let extras: Vec<&str> = [
        (s.confidence_bands, cb_label),
        (s.prediction_bands, "prediction bands"),
        (s.interpolate_unknowns, "standard-curve inverse/forward unknown interpolation"),
        (s.standard_addition, std_add_label),
        (s.extend_line_to_x_intercept, "fitted line extended to X-intercept"),
    ]
    .into_iter()
    .filter_map(|(enabled, label)| enabled.then_some(label))
    .collect();
    let replicate_mode = if s.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        " Replicates within each row were collapsed to unweighted row means (1 observation per row)."
    } else {
        ""
    };
    let ancova_clause = if non_origin_fixed {
        ""
    } else if forced_origin {
        " and ANCOVA comparison of slopes when multiple datasets are present"
    } else {
        " and ANCOVA comparison of slopes and intercepts when multiple datasets are present"
    };
    let conf_pct = format_exact_float(res.analysis.confidence_level.percent());
    let df_clause = if fixed_pt.is_some() { "DFn = 1, DFd = N - 1" } else { "DFn = 1, DFd = N - 2" };
    let intercept_ci_clause = if fixed_pt.is_some_and(|(x0, _)| x0 == 0.0) {
        format!(" Confidence intervals are reported at the {conf_pct}% level (Y-intercept CI fixed by constraint).")
    } else {
        format!(" Slope and Y-intercept confidence intervals are reported at the {conf_pct}% level.")
    };
    let ledger_clause = format_linear_summary_clause(res);
    let extra_str = if extras.is_empty() { String::new() } else { format!(" Enabled outputs: {}.", extras.join(", ")) };
    let precision_str = super::format_fit_precision_note(res, source_ds).map_or_else(String::new, |n| format!(" {n}"));
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Ordinary least-squares simple linear regression (Draper & Smith 1998) was fitted {constraint} (slope F test {df_clause}), including a runs test for departure from linearity{ancova_clause}.{intercept_ci_clause}{ledger_clause}{replicate_mode}{extra_str}{range}{plot_bounds}{precision_str}"
    ))])]
}

fn format_linear_summary_clause(res: &ResultSheet) -> String {
    if !res.is_computed_readable() {
        return String::new();
    }
    let mut details = Vec::new();
    if let Some(tab) = res.tabs.iter().find(|t| t.id == "linear_summary") {
        let eq_row = tab.row_labels.iter().position(|r| r == "Equation").and_then(|idx| tab.rows.get(idx));
        let df_row = tab.row_labels.iter().position(|r| r == "F (DFn, DFd)").and_then(|idx| tab.rows.get(idx));
        fn text_at(row: Option<&Vec<curvebook_doc::ResultCell>>, col: usize) -> Option<&str> {
            match row?.get(col)? {
                curvebook_doc::ResultCell::Text(s) => Some(s.as_str()),
                _ => None,
            }
        }
        let multi_ds = tab.column_headers.len() > 1;
        let mut eq_parts = Vec::new();
        let mut df_parts = Vec::new();
        for (col, hdr) in tab.column_headers.iter().enumerate() {
            if let Some(eq) = text_at(eq_row, col) {
                eq_parts.push(if multi_ds { format!("{hdr}: {eq}") } else { eq.to_owned() });
            }
            if let Some(df_txt) = text_at(df_row, col) {
                df_parts.push(if multi_ds { format!("{hdr}: ({df_txt})") } else { format!("({df_txt})") });
            }
        }
        if !eq_parts.is_empty() {
            let lbl = if eq_parts.len() > 1 { "equations" } else { "equation" };
            details.push(format!("{lbl} {}", eq_parts.join(", ")));
        }
        if !df_parts.is_empty() {
            details.push(format!("slope F df = {}", df_parts.join(", ")));
        }
    }
    if let Some(acc) = &res.observation_accounting {
        let omitted = acc.omitted_missing.saturating_add(acc.ignored_non_numeric_cells);
        details.push(format!(
            "n = {} analyzed, {} user-excluded, {} omitted/missing, {} excluded by X range",
            acc.analyzed, acc.excluded_cells, omitted, acc.omitted_out_of_range
        ));
    }
    if details.is_empty() { String::new() } else { format!(" Summary: {}.", details.join("; ")) }
}

pub(crate) fn describe_simple_logistic(s: &SimpleLogisticSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    let up_to_date = res.is_computed_readable();
    let has_finite_fit = !up_to_date || res.scalars.iter().any(|sc| sc.key == "Beta1" && sc.value.is_finite());
    let has_roc_auc = !up_to_date || res.scalars.iter().any(|sc| sc.key == "ROC_AUC" && sc.value.is_finite());
    let separated_labels: Vec<String> = if up_to_date {
        res.tabs
            .iter()
            .find(|t| t.id == "goodness-of-fit")
            .map(|t| {
                t.row_labels
                    .iter()
                    .zip(t.rows.iter())
                    .filter_map(|(lbl, row)| {
                        if !lbl.ends_with("Separation status") {
                            return None;
                        }
                        match row.first() {
                            Some(curvebook_doc::ResultCell::Text(txt)) => {
                                let trimmed = txt.trim();
                                let low = trimmed.to_ascii_lowercase();
                                if trimmed.is_empty() || low == "none" || low.starts_with("none (") { None } else { Some(trimmed.to_owned()) }
                            }
                            _ => None,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    if up_to_date && !has_finite_fit {
        let diag = if separated_labels.is_empty() {
            String::from("complete/quasi-complete separation or collinearity")
        } else {
            separated_labels.join("; ")
        };
        return vec![ReportBlock::Paragraph(vec![plain(format!(
            "Standalone simple binary logistic regression (logit P(Y=1 | X) = beta_0 + beta_1 * X) attempted maximum-likelihood IRLS fitting on single-subcolumn XY data with Y in {{0, 1}}, but {diag} was detected; unpenalized parameter estimates, asymptotic standard errors, profile-likelihood confidence intervals, pseudo-R^2 metrics, and ROC AUC were therefore non-estimable and omitted (Hosmer, Lemeshow & Sturdivant 2013; Heinze & Schemper 2002)."
        ))])];
    }

    let mut extras = Vec::new();
    if s.confidence_bands {
        extras.push("sigmoid probability confidence bands");
    }
    if s.emit_row_classification {
        extras.push("row-level classification and automatic prediction for blank-Y rows");
    }
    let extra_str = if extras.is_empty() { String::new() } else { format!(" Enabled outputs: {}.", extras.join(", ")) };
    let range_str = match (s.plot_x_min, s.plot_x_max) {
        (Some(lo), Some(hi)) => format!(" The fitted sigmoid curve was evaluated over X in [{lo}, {hi}]."),
        (Some(lo), None) => format!(" The fitted sigmoid curve started at X = {lo}."),
        (None, Some(hi)) => format!(" The fitted sigmoid curve ended at X = {hi}."),
        (None, None) => String::new(),
    };
    let roc_clause = if has_roc_auc { ", apparent in-sample ROC AUC (inferential DeLong CI and P omitted)" } else { "" };
    let partial_sep_note = if !separated_labels.is_empty() {
        format!(
            " Separation or collinearity ({}) was detected on one or more datasets, where unpenalized estimates, confidence intervals, and ROC AUC were omitted.",
            separated_labels.join("; ")
        )
    } else {
        String::new()
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Standalone simple binary logistic regression (logit P(Y=1 | X) = beta_0 + beta_1 * X) was fitted by Newton-Raphson / Fisher scoring IRLS maximum likelihood on single-subcolumn XY data with Y in {{0, 1}}. Parameter inference included asymptotic standard errors, Wald Z-tests, likelihood-ratio G^2 test against the intercept-only null, asymmetrical profile-likelihood confidence intervals (including odds ratios and X at 50%), deviance, AICc, Tjur's R^2, Cox-Snell R^2{roc_clause}, classification at cutoff {}, and explicit collinearity / separation diagnostics (Hosmer, Lemeshow & Sturdivant 2013; Tjur 2009; Heinze & Schemper 2002).{partial_sep_note}{extra_str}{range_str}",
        s.classification_cutoff
    ))])]
}

pub(in crate::describe_regression) fn describe_theoretical_distribution_plot(dist: &TheoreticalDistributionSpec) -> Vec<ReportBlock> {
    let fam_lbl = match dist.family {
        TheoreticalDistributionFamily::Normal => "Normal (Gaussian)",
        TheoreticalDistributionFamily::StudentT => "Student's t",
        TheoreticalDistributionFamily::FisherF => "Fisher-Snedecor F",
        TheoreticalDistributionFamily::ChiSquare => "Chi-square",
        TheoreticalDistributionFamily::Binomial => "Binomial",
        TheoreticalDistributionFamily::Poisson => "Poisson",
    };
    let mode_lbl = if dist.cumulative {
        "cumulative distribution function (CDF)"
    } else if matches!(dist.family, TheoreticalDistributionFamily::Binomial | TheoreticalDistributionFamily::Poisson) {
        "probability mass function (PMF)"
    } else {
        "probability density function (PDF)"
    };
    let params_str: Vec<String> = dist.parameters.iter().map(|&p| format_exact_float(p)).collect();
    let shade_note = match dist.tail_shade {
        DistributionTailShade::None => String::new(),
        DistributionTailShade::LowerTail { cutoff } => format!(" Shaded lower tail X <= {}.", format_exact_float(cutoff)),
        DistributionTailShade::UpperTail { cutoff } => format!(" Shaded upper tail X >= {}.", format_exact_float(cutoff)),
        DistributionTailShade::TwoTailed { lower, upper } => {
            format!(" Shaded outer tails X <= {} and X >= {}.", format_exact_float(lower), format_exact_float(upper))
        }
        DistributionTailShade::Between { lower, upper } => {
            format!(" Shaded central interval [{}, {}].", format_exact_float(lower), format_exact_float(upper))
        }
    };
    plain_para(format!(
        "Theoretical {fam_lbl} {mode_lbl} was evaluated across a deterministic grid (parameters: [{}]), emitting an analyzable coordinate table and summary scalars.{shade_note}",
        params_str.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::describe_linear_regression;
    use crate::describe::describe_analysis_kind;
    use crate::render::render_blocks;
    use crate::{ReportBlock, ReportFormat};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, DescriptiveSpec, LinearRegressionSpec, ObservationAccounting, ObservationAccountingKind,
        ProjectDocument, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    };

    #[test]
    fn methods_report_discloses_undefined_means_and_tied_x_auc() {
        let doc = ProjectDocument::new("R39.12").unwrap();
        let desc_spec = DescriptiveSpec::default();
        let desc_an = AnalysisSpec::new("an-desc", "s1", AnalysisKind::DescriptiveStats(desc_spec.clone())).unwrap();
        let mut desc_res = ResultSheet::new(desc_an.clone()).unwrap();
        desc_res.status = ResultStatus::UpToDate;
        desc_res.tabs.push(ResultTab {
            id: String::from("desc-summary"),
            title: String::from("Descriptive Statistics"),
            kind: ResultTabKind::DescriptiveSummary,
            column_headers: vec![String::from("Pos"), String::from("NonPos")],
            row_labels: vec![String::from("Geometric mean"), String::from("Harmonic mean")],
            rows: vec![
                vec![
                    ResultCell::Number { value: 2.0, prefix: None, units: None },
                    ResultCell::Text(String::from("Undefined: column contains zero or negative values")),
                ],
                vec![
                    ResultCell::Number { value: 1.5, prefix: None, units: None },
                    ResultCell::Text(String::from("Undefined: column contains zero or non-positive values")),
                ],
            ],
            footnotes: Vec::new(),
        });
        let desc_text = render_blocks(&describe_analysis_kind(&doc, &desc_an, &desc_res, None), ReportFormat::PlainText);
        assert!(desc_text.contains("Geometric mean was undefined for NonPos"), "got: {desc_text}");
        assert!(desc_text.contains("Harmonic mean was undefined for NonPos"), "got: {desc_text}");
        assert!(desc_text.contains("arithmetic mean not substituted"), "got: {desc_text}");

        let auc_spec = AreaUnderCurveSpec::default();
        let auc_an = AnalysisSpec::new("an-auc", "s1", AnalysisKind::AreaUnderCurve(auc_spec.clone())).unwrap();
        let mut auc_res = ResultSheet::new(auc_an.clone()).unwrap();
        auc_res.status = ResultStatus::UpToDate;
        auc_res.scalars.push(ResultScalarEntry { key: String::from("RepeatedXValuesAveraged"), data_set_index: Some(0), value: 2.0, units: None });
        let auc_text = render_blocks(&describe_analysis_kind(&doc, &auc_an, &auc_res, None), ReportFormat::PlainText);
        assert!(auc_text.contains("Repeated/tied X values were handled by arithmetic mean of Y at each distinct sorted X"), "got: {auc_text}");
        assert!(auc_text.contains("2 duplicate X row(s) averaged"), "got: {auc_text}");
    }

    fn render_plain(blocks: &[ReportBlock]) -> String {
        blocks
            .iter()
            .filter_map(|b| match b {
                ReportBlock::Paragraph(runs) => Some(
                    runs.iter()
                        .map(|r| match r {
                            crate::TextRun::Plain(s) | crate::TextRun::Bold(s) | crate::TextRun::Code(s) => s.as_str(),
                            crate::TextRun::Math { plain, .. } => plain.as_str(),
                        })
                        .collect::<String>(),
                ),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn linear_regression_methods_report_includes_conf_df_equation_and_ledger() -> Result<(), Box<dyn std::error::Error>> {
        let lin_free = LinearRegressionSpec::default();
        let mut spec_free = AnalysisSpec::new("r-lin", "d-lin", AnalysisKind::LinearRegression(lin_free))?;
        spec_free.confidence_level = curvebook_math::ConfidenceLevel::new(99.9)?;
        let mut rs_free = ResultSheet::new(spec_free)?;
        rs_free.status = ResultStatus::UpToDate;
        rs_free.observation_accounting = Some(ObservationAccounting {
            excluded_cells: 1,
            omitted_missing: 2,
            omitted_out_of_range: 1,
            ..ObservationAccounting::new(ObservationAccountingKind::Unpaired, 6)
        });
        rs_free.tabs.push(ResultTab {
            id: String::from("linear_summary"),
            title: String::from("Best-Fit Values"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("A")],
            row_labels: vec![String::from("F (DFn, DFd)"), String::from("Equation")],
            rows: vec![vec![ResultCell::Text(String::from("1, 4"))], vec![ResultCell::Text(String::from("Y = 1.99714*X + 0.126667"))]],
            footnotes: Vec::new(),
        });
        let txt = render_plain(&describe_linear_regression(&lin_free, &rs_free, None));
        assert!(txt.contains("99.9%"), "{txt}");
        assert!(txt.contains("DFn = 1, DFd = N - 2"), "{txt}");
        assert!(txt.contains("Y = 1.99714*X + 0.126667"), "{txt}");
        assert!(txt.contains("1, 4"), "{txt}");
        assert!(txt.contains("n = 6 analyzed, 1 user-excluded, 2 omitted/missing, 1 excluded by X range"), "{txt}");

        let lin_orig = LinearRegressionSpec { force_through_origin: true, ..LinearRegressionSpec::default() };
        let spec_orig = AnalysisSpec::new("r-orig", "d-lin", AnalysisKind::LinearRegression(lin_orig))?;
        let rs_orig = ResultSheet::new(spec_orig)?;
        let txt_orig = render_plain(&describe_linear_regression(&lin_orig, &rs_orig, None));
        assert!(txt_orig.contains("DFn = 1, DFd = N - 1"), "{txt_orig}");
        assert!(txt_orig.contains("fixed by constraint"), "{txt_orig}");

        // Non-origin fixed point (X0 = 2.0) must NOT say Y-intercept CI is fixed by constraint.
        let lin_fp = LinearRegressionSpec { fixed_point: Some((2.0, 5.0)), ..LinearRegressionSpec::default() };
        let spec_fp = AnalysisSpec::new("r-fp", "d-lin", AnalysisKind::LinearRegression(lin_fp))?;
        let rs_fp = ResultSheet::new(spec_fp)?;
        let txt_fp = render_plain(&describe_linear_regression(&lin_fp, &rs_fp, None));
        assert!(!txt_fp.contains("fixed by constraint"), "{txt_fp}");

        // Multi-dataset linear summary emits one labeled equation and F df per dataset.
        let mut rs_multi = ResultSheet::new(AnalysisSpec::new("r-multi", "d-lin", AnalysisKind::LinearRegression(lin_free))?)?;
        rs_multi.status = ResultStatus::UpToDate;
        rs_multi.tabs.push(ResultTab {
            id: String::from("linear_summary"),
            title: String::from("Best-Fit Values"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Control"), String::from("Treated")],
            row_labels: vec![String::from("F (DFn, DFd)"), String::from("Equation")],
            rows: vec![
                vec![ResultCell::Text(String::from("1, 4")), ResultCell::Text(String::from("1, 6"))],
                vec![ResultCell::Text(String::from("Y = 2*X + 1")), ResultCell::Text(String::from("Y = 3*X - 0.5"))],
            ],
            footnotes: Vec::new(),
        });
        let txt_multi = render_plain(&describe_linear_regression(&lin_free, &rs_multi, None));
        assert!(txt_multi.contains("Control: Y = 2*X + 1"), "{txt_multi}");
        assert!(txt_multi.contains("Treated: Y = 3*X - 0.5"), "{txt_multi}");
        assert!(txt_multi.contains("Control: (1, 4)"), "{txt_multi}");
        assert!(txt_multi.contains("Treated: (1, 6)"), "{txt_multi}");
        Ok(())
    }
}
