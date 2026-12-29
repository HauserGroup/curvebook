//! Synchronization of linear-regression range and R-squared threshold text buffers.

use curvebook_doc::AnalysisKind;

use crate::error::UiError;

const LINEAR_RANGE_INPUT_PREFIX: &str = "fit.lr.range.input.";
const R_SQUARED_THRESHOLD_INPUT: &str = "fit.diagnostics.r2.input";
const LINEAR_RANGE_FIELDS: [(&str, &str); 5] = [
    ("x_min", "Ignore points where X <"),
    ("x_max", "Ignore points where X >"),
    ("plot_min", "Curve start X"),
    ("plot_max", "Curve end X"),
    ("segments", "Curve segments"),
];

fn linear_range_field_text<'a>(app: &'a crate::UiApp, field: &str) -> Option<&'a str> {
    app.interaction.text_field_buffers.get(&format!("{LINEAR_RANGE_INPUT_PREFIX}{field}")).map(|buffer| buffer.text.trim())
}

fn read_linear_range_inputs(
    app: &crate::UiApp,
    mut fit: curvebook_doc::LinearRegressionSpec,
) -> Result<curvebook_doc::LinearRegressionSpec, UiError> {
    let bound = |(field, label), current| match linear_range_field_text(app, field) {
        None => Ok(current),
        Some("") => Ok(None),
        Some(text) => crate::grid_view::parse_localized_number_input(text, &app.locale_preset)
            .map(Some)
            .ok_or_else(|| UiError::InvalidParam(format!("Enter a finite number for “{label}”."))),
    };
    let (lo, hi) = fit.x_range_filter.unwrap_or_default();
    let [min_field, max_field, plot_min_field, plot_max_field, (segments_field, _)] = LINEAR_RANGE_FIELDS;
    let has_x_filter_input = linear_range_field_text(app, min_field.0).is_some() || linear_range_field_text(app, max_field.0).is_some();
    let lo = bound(min_field, lo)?;
    let hi = bound(max_field, hi)?;
    if matches!((lo, hi), (Some(lo), Some(hi)) if lo > hi) {
        return Err(UiError::InvalidParam("The lower X filter bound must be at or below the upper bound.".to_owned()));
    }
    if has_x_filter_input {
        fit.x_range_filter = (lo.is_some() || hi.is_some()).then_some((lo, hi));
    }
    fit.plot_x_min = bound(plot_min_field, fit.plot_x_min)?;
    fit.plot_x_max = bound(plot_max_field, fit.plot_x_max)?;
    // When `extend_line_to_x_intercept` is active, `resolve_linear_grid_bounds` widens an omitted
    // (`None`) plot bound to include the X-intercept, so comparing an explicit plot bound against
    // the filter bound on the omitted side can reject valid saved specs.
    let eff_plot_min = if fit.extend_line_to_x_intercept { fit.plot_x_min } else { fit.plot_x_min.or(lo) };
    let eff_plot_max = if fit.extend_line_to_x_intercept { fit.plot_x_max } else { fit.plot_x_max.or(hi) };
    if matches!((eff_plot_min, eff_plot_max), (Some(start), Some(end)) if start >= end) {
        return Err(UiError::InvalidParam("The curve start X must be strictly less than the curve end X.".to_owned()));
    }
    if let Some(text) = linear_range_field_text(app, segments_field) {
        fit.plot_segments = if text.is_empty() {
            None
        } else {
            let max = curvebook_doc::LinearRegressionSpec::MAX_PLOT_SEGMENTS;
            let segments = text.parse::<usize>().ok().filter(|value| (1..=max).contains(value));
            Some(segments.ok_or_else(|| UiError::InvalidParam(format!("Curve segments needs a whole number from 1 to {max}.")))?)
        };
    }
    Ok(fit)
}

fn read_r_squared_threshold(app: &crate::UiApp, current: Option<f64>) -> Result<Option<f64>, UiError> {
    let Some(text) = app.interaction.text_field_buffers.get(R_SQUARED_THRESHOLD_INPUT).map(|buf| buf.text.trim()) else {
        return Ok(current);
    };
    if text.is_empty() {
        return Ok(None);
    }
    crate::grid_view::parse_localized_number_input(text, &app.locale_preset)
        .filter(|value| (0.0..=1.0).contains(value))
        .map(Some)
        .ok_or_else(|| UiError::InvalidParam("Enter an R² threshold from 0 to 1 or leave it blank.".to_owned()))
}

/// Synchronize pending linear-regression range and nonlinear R² threshold text buffers into the active `edit_params` draft.
///
/// # Errors
/// Returns [`UiError`] if any buffered numeric input is malformed or inverted.
pub(crate) fn sync_fit_parameter_inputs(app: &mut crate::UiApp) -> Result<(), UiError> {
    let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() else {
        return Ok(());
    };
    let kind = match &spec.kind {
        AnalysisKind::LinearRegression(fit) => {
            let fit = read_linear_range_inputs(app, *fit)?;
            AnalysisKind::LinearRegression(fit)
        }
        AnalysisKind::NonlinearRegression(fit) if app.interaction.text_field_buffers.contains_key(R_SQUARED_THRESHOLD_INPUT) => {
            let mut fit = fit.clone();
            fit.flag_r_squared_below = read_r_squared_threshold(app, fit.flag_r_squared_below)?;
            AnalysisKind::NonlinearRegression(fit)
        }
        _ => return Ok(()),
    };
    if let Some(draft) = app.canvas_dialogs.edit_params.draft.as_mut() {
        draft.update_kind(kind);
    }
    Ok(())
}

/// Clear transient linear-range and R² threshold text buffers when closing `EditAnalysisParameters`.
pub(crate) fn clear_fit_parameter_inputs(app: &mut crate::UiApp) {
    app.interaction.text_field_buffers.retain(|id, _| id != R_SQUARED_THRESHOLD_INPUT && !id.starts_with(LINEAR_RANGE_INPUT_PREFIX));
}
