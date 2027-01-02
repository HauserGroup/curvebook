//! Linear / Deming Regression, Simple Logistic Regression, and shared numeric input helpers.

use curvebook_doc::{AnalysisKind, AnalysisSpec, DemingErrorSpec, ReplicateFitMode, SheetId};
use egui::{Id, Ui};

use crate::UiApp;
use crate::i18n::{LocalePreset, tr};
use crate::modal_predicates::ControlEnablement;

use crate::egui_shell::PendingUiIntents;
pub(super) use crate::egui_shell::form_ctx::NumericBounds;
use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, edit_analysis_draft};

use super::StatsModalsEguiState;
use super::helpers::render_dataset_checklist;
use super::term_glossary::{glm_family_definition, glm_vif_definition, linear_model_definition};

pub(super) struct NumericInputSpec<'a> {
    pub(super) salt: (&'a str, &'a str),
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) current: f64,
    pub(super) bounds: NumericBounds,
}

pub(super) fn render_linear_numeric_input(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    locale_preset: &LocalePreset,
    input: NumericInputSpec<'_>,
) -> Option<f64> {
    let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
    let key = Id::unique((input.salt.0, session_tag, state.open_generation, input.salt.1));
    form.f64_input_validated(
        crate::egui_shell::form_ctx::ValidatedF64Spec {
            widget_id: input.widget_id,
            draft_id: key,
            label: input.label,
            width_pt: 72.0,
            height_pt: 24.0,
            current_value: input.current,
            bounds: input.bounds,
        },
        locale_preset,
        &mut state.numeric_field_errors,
    )
}

pub(super) fn render_numeric_field_errors(form: &mut FormCtx<'_>, state: &StatsModalsEguiState, widget_ids: &[&str]) {
    for &wid in widget_ids {
        if let Some(err) = state.numeric_field_errors.get(wid) {
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&err_resp, crate::egui_shell::FrameInspectEntryInput::new(&format!("{wid}.error"), "alert", err));
        }
    }
}

/// Render a localized numeric textbox whose visible label is already provided by an adjacent checkbox,
/// while still exposing a non-empty localized AccessKit name and validation label (`I9.2`/`I6.8`).
fn render_checkbox_paired_numeric_input(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    locale_preset: &LocalePreset,
    input: NumericInputSpec<'_>,
) -> Option<f64> {
    let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
    let draft_id = Id::unique((input.salt.0, session_tag, state.open_generation, input.salt.1));
    let canonical = if input.current.is_finite() { crate::i18n::format_localized_draft_f64(input.current, locale_preset) } else { String::new() };
    crate::egui_shell::keep_alive_temp::<String>(form.ui.ctx(), draft_id);
    let mut draft: String = form.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
    let resp = crate::egui_shell::ui_kit::input_border_scope(form.ui, form.tokens, |ui| {
        ui.add_sized(
            egui::Vec2::new(72.0, form.tokens.metrics.min_hit_target_pt),
            crate::egui_shell::ui_kit::singleline_text_edit(&mut draft).id(draft_id),
        )
    });
    let acc_label = input.label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, acc_label.clone()));
    form.record_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new(input.widget_id, "textbox", input.label).value(Some(serde_json::json!(draft))),
    );
    let mut updated = None;
    if resp.changed() {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
        match input.bounds.validate_draft(&draft, locale_preset, input.label) {
            Ok(parsed) => {
                state.numeric_field_errors.remove(input.widget_id);
                updated = Some(parsed);
            }
            Err(err) => {
                state.numeric_field_errors.insert(input.widget_id.to_owned(), err);
            }
        }
    } else if resp.has_focus() || resp.lost_focus() {
        match input.bounds.validate_draft(&draft, locale_preset, input.label) {
            Ok(_) => {
                state.numeric_field_errors.remove(input.widget_id);
            }
            Err(err) => {
                state.numeric_field_errors.insert(input.widget_id.to_owned(), err);
            }
        }
    } else if let Err(err) = input.bounds.validate_draft(&draft, locale_preset, input.label) {
        state.numeric_field_errors.insert(input.widget_id.to_owned(), err);
    } else {
        state.numeric_field_errors.remove(input.widget_id);
        if draft != canonical {
            form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
        }
    }
    updated
}

const LIN_RANGE_ERR_KEYS: [&str; 7] = [
    "fit.lr.range.input.x_min",
    "fit.lr.range.input.x_max",
    "fit.lr.range.input.x_order",
    "fit.lr.range.input.plot_min",
    "fit.lr.range.input.plot_max",
    "fit.lr.range.input.plot_order",
    "fit.lr.range.input.segments",
];

/// Re-localize Linear Regression Range & Curve draft strings when `locale_preset.decimal_separator`
/// changes mid-session so untouched localized drafts remain valid (`#35 item 8`).
pub(super) fn relocalize_linear_range_drafts(state: &mut StatsModalsEguiState, old_sep: char, new_preset: &LocalePreset) {
    let old_preset = if old_sep == ',' { LocalePreset::comma_semicolon("de") } else { LocalePreset::period_comma("en") };
    for draft in [&mut state.lin_x_min_draft, &mut state.lin_x_max_draft, &mut state.lin_plot_min_draft, &mut state.lin_plot_max_draft] {
        let trimmed = draft.trim();
        if !trimmed.is_empty()
            && let Some(val) = crate::grid_view::parse_localized_number_input(trimmed, &old_preset).filter(|v| v.is_finite())
        {
            *draft = crate::i18n::format_localized_draft_f64(val, new_preset);
        }
    }
}

/// Validate Linear Regression Range & Curve draft bounds into `state.numeric_field_errors`
/// regardless of which tab is currently visible (`I7.1`).
pub(super) fn sync_linear_range_errors(locale_preset: &LocalePreset, extend_line_to_x_intercept: bool, state: &mut StatsModalsEguiState) {
    let parse_opt = |raw: &str, key: &str, label: &str, errs: &mut std::collections::BTreeMap<String, String>| -> Option<f64> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            errs.remove(key);
            return None;
        }
        match crate::grid_view::parse_localized_number_input(trimmed, locale_preset).filter(|v| v.is_finite()) {
            Some(v) => {
                errs.remove(key);
                Some(v)
            }
            None => {
                errs.insert(key.to_owned(), format!("Enter a finite number for “{label}”."));
                None
            }
        }
    };
    let lo = parse_opt(&state.lin_x_min_draft, "fit.lr.range.input.x_min", "Restrict fit X >=", &mut state.numeric_field_errors);
    let hi = parse_opt(&state.lin_x_max_draft, "fit.lr.range.input.x_max", "Restrict fit X <=", &mut state.numeric_field_errors);
    if matches!((lo, hi), (Some(a), Some(b)) if a > b) {
        state
            .numeric_field_errors
            .insert(String::from("fit.lr.range.input.x_order"), String::from("The lower X filter bound must be at or below the upper bound."));
    } else {
        state.numeric_field_errors.remove("fit.lr.range.input.x_order");
    }
    let plot_lo = parse_opt(&state.lin_plot_min_draft, "fit.lr.range.input.plot_min", "Plot curve start X", &mut state.numeric_field_errors);
    let plot_hi = parse_opt(&state.lin_plot_max_draft, "fit.lr.range.input.plot_max", "Plot curve end X", &mut state.numeric_field_errors);
    // When `extend_line_to_x_intercept` is active, an omitted (`None`) plot bound can be widened
    // to include the X-intercept in `resolve_linear_grid_bounds`, so only reject directly ordered
    // explicit plot bounds in that mode.
    let eff_plot_lo = if extend_line_to_x_intercept { plot_lo } else { plot_lo.or(lo) };
    let eff_plot_hi = if extend_line_to_x_intercept { plot_hi } else { plot_hi.or(hi) };
    if matches!((eff_plot_lo, eff_plot_hi), (Some(a), Some(b)) if a >= b) {
        state
            .numeric_field_errors
            .insert(String::from("fit.lr.range.input.plot_order"), String::from("The curve start X must be strictly less than the curve end X."));
    } else {
        state.numeric_field_errors.remove("fit.lr.range.input.plot_order");
    }
    let seg_trimmed = state.lin_segments_draft.trim();
    if seg_trimmed.is_empty() {
        state.numeric_field_errors.remove("fit.lr.range.input.segments");
    } else {
        let max = curvebook_doc::LinearRegressionSpec::MAX_PLOT_SEGMENTS;
        if seg_trimmed.parse::<usize>().ok().is_some_and(|n| (1..=max).contains(&n)) {
            state.numeric_field_errors.remove("fit.lr.range.input.segments");
        } else {
            state
                .numeric_field_errors
                .insert(String::from("fit.lr.range.input.segments"), format!("Curve segments needs a whole number from 1 to {max}."));
        }
    }
}

/// Validate Linear Regression Range & Curve draft bounds inline and display field alerts (`I7.1`).
pub(super) fn validate_and_render_linear_range_errors(
    form: &mut FormCtx<'_>,
    locale_preset: &LocalePreset,
    extend_line_to_x_intercept: bool,
    state: &mut StatsModalsEguiState,
) {
    sync_linear_range_errors(locale_preset, extend_line_to_x_intercept, state);
    render_numeric_field_errors(form, state, &LIN_RANGE_ERR_KEYS);
}

pub(super) struct OptionalNumericInputSpec<'a> {
    pub(super) salt: (&'a str, &'a str),
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) hint: &'a str,
    pub(super) current: Option<f64>,
}

pub(super) fn render_optional_numeric_input(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    locale_preset: &LocalePreset,
    input: OptionalNumericInputSpec<'_>,
) -> Option<Option<f64>> {
    let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
    let key = Id::unique((input.salt.0, session_tag, state.open_generation, input.salt.1));
    form.optional_f64_input(
        crate::egui_shell::form_ctx::OptionalF64Spec {
            widget_id: input.widget_id,
            error_key: input.widget_id,
            draft_id: key,
            label: input.label,
            hint: input.hint,
            width_pt: 82.0,
            current_value: input.current,
        },
        locale_preset,
        &mut state.numeric_field_errors,
    )
}

pub(super) fn render_linear_regression_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    lin: &curvebook_doc::LinearRegressionSpec,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let locale = tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title_with_tooltip(
        "Regression Model",
        "Choose ordinary least squares (error in Y only) or Deming Model II (measurement error in both X and Y).",
    );
    if let Some(deming) = form.radio_grid(
        [
            RadioItem::new("edit.lin.ols", "Ordinary Least Squares (Model I)", false).with_definition(linear_model_definition(locale, false)),
            RadioItem::new("edit.lin.deming", "Deming Model II (Error in both X and Y)", true).with_definition(linear_model_definition(locale, true)),
        ],
        |&val| lin.deming_model_ii == val,
    ) && deming != lin.deming_model_ii
    {
        if deming {
            state.toggle_memory.lin_ols_opts = Some(super::SavedLinOlsOpts {
                force_through_origin: lin.force_through_origin,
                fixed_point: lin.fixed_point,
                standard_addition: lin.standard_addition,
                replicate_fit_mode: lin.replicate_fit_mode,
            });
        }
        let restored_ols = state.toggle_memory.lin_ols_opts;
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                l.deming_model_ii = deming;
                if deming {
                    l.force_through_origin = false;
                    l.fixed_point = None;
                    l.standard_addition = false;
                    l.replicate_fit_mode = ReplicateFitMode::IndividualReplicates;
                } else {
                    l.deming_error = DemingErrorSpec::default();
                    l.deming_error_from_duplicates = false;
                    if let Some(prev) = restored_ols {
                        l.force_through_origin = prev.force_through_origin;
                        l.fixed_point = prev.fixed_point;
                        l.standard_addition = prev.standard_addition;
                        l.replicate_fit_mode = prev.replicate_fit_mode;
                    }
                }
            }
        });
    }
    let ols_only_en = if lin.deming_model_ii { ControlEnablement::disabled("Unavailable in Deming Model II.") } else { ControlEnablement::enabled() };
    if form.modal_checkbox(
        "edit.lin.origin",
        "Force line through origin (X=0, Y=0)",
        lin.force_through_origin && lin.fixed_point.is_none(),
        &ols_only_en,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                let next_val = !(lin.force_through_origin && lin.fixed_point.is_none());
                l.force_through_origin = next_val;
                if next_val {
                    l.fixed_point = None;
                }
            }
        });
    }
    if form.modal_checkbox("edit.lin.fixed_point", tr(locale, "linear.fixed_point"), lin.fixed_point.is_some(), &ols_only_en) {
        if let Some(fp) = lin.fixed_point {
            state.toggle_memory.lin_fixed_point = Some(fp);
        }
        let restored_fp = state.toggle_memory.lin_fixed_point.unwrap_or((0.0, 0.0));
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                if lin.fixed_point.is_some() {
                    l.fixed_point = None;
                } else {
                    l.fixed_point = Some(restored_fp);
                    l.force_through_origin = false;
                }
            }
        });
    }
    if !lin.deming_model_ii
        && let Some((x0, y0)) = lin.fixed_point
    {
        form.horizontal_wrapped(|row| {
            if let Some(new_x0) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_lin_fp_x0", sid),
                    widget_id: "edit.lin.fixed_point_x0",
                    label: tr(locale, "linear.fixed_point_x0"),
                    current: x0,
                    bounds: NumericBounds::AnyFinite,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::LinearRegression(l) = kind {
                        l.fixed_point = Some((new_x0, y0));
                    }
                });
            }
            if let Some(new_y0) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_lin_fp_y0", sid),
                    widget_id: "edit.lin.fixed_point_y0",
                    label: tr(locale, "linear.fixed_point_y0"),
                    current: y0,
                    bounds: NumericBounds::AnyFinite,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::LinearRegression(l) = kind {
                        l.fixed_point = Some((x0, new_y0));
                    }
                });
            }
        });
        render_numeric_field_errors(&mut form, state, &["edit.lin.fixed_point_x0", "edit.lin.fixed_point_y0"]);
    } else {
        state.numeric_field_errors.remove("edit.lin.fixed_point_x0");
        state.numeric_field_errors.remove("edit.lin.fixed_point_y0");
    }
    form.check_list(
        [
            CheckItem::new("edit.lin.standard_addition", tr(locale, "linear.standard_addition"), lin.standard_addition, true)
                .with_enablement(ols_only_en.clone()),
            CheckItem::new("edit.lin.extend_x_int", tr(locale, "linear.extend_x_int"), lin.extend_line_to_x_intercept, false),
        ],
        |is_std_add| {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::LinearRegression(l) = kind {
                    if is_std_add {
                        l.standard_addition = !lin.standard_addition;
                    } else {
                        l.extend_line_to_x_intercept = !lin.extend_line_to_x_intercept;
                    }
                }
            });
        },
    );
    form.section_title_with_tooltip(
        tr(locale, "fit.rep.title"),
        "Fit every individual replicate observation (preserving degrees of freedom) or fit only the mean of each row.",
    );
    if let Some(mode) = form.segmented_row([
        SegmentItem::new(
            "edit.lin.rep.individual",
            tr(locale, "fit.rep.individual"),
            ReplicateFitMode::IndividualReplicates,
            lin.replicate_fit_mode == ReplicateFitMode::IndividualReplicates,
        )
        .with_enablement(ols_only_en.clone()),
        SegmentItem::new(
            "edit.lin.rep.row_means",
            tr(locale, "fit.rep.row_means"),
            ReplicateFitMode::RowMeansOnly,
            lin.replicate_fit_mode == ReplicateFitMode::RowMeansOnly,
        )
        .with_enablement(ols_only_en),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                l.replicate_fit_mode = mode;
            }
        });
    }
    if lin.deming_model_ii {
        render_deming_error_controls(&mut form, app, state, spec, lin, intents);
    } else {
        state.numeric_field_errors.remove("edit.lin.deming.sd_x");
        state.numeric_field_errors.remove("edit.lin.deming.sd_y");
        state.numeric_field_errors.remove("edit.lin.deming.lambda");
    }
    if form.modal_checkbox("edit.lin.interp", "Interpolate unknowns from standard curve", lin.interpolate_unknowns, &ControlEnablement::enabled()) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                l.interpolate_unknowns = !lin.interpolate_unknowns;
            }
        });
    }
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

fn render_deming_error_controls(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    lin: &curvebook_doc::LinearRegressionSpec,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    form.section_title_with_tooltip(
        tr(locale, "linear.deming_error_section"),
        "Specify how X and Y measurement error variances are weighted in Deming Model II regression.",
    );
    let is_equal = matches!(lin.deming_error, DemingErrorSpec::EqualError);
    let is_sds = matches!(lin.deming_error, DemingErrorSpec::StandardDeviations { .. });
    let is_ratio = matches!(lin.deming_error, DemingErrorSpec::VarianceRatio { .. });

    if form.modal_radio("edit.lin.deming.equal", tr(locale, "linear.deming_equal_error"), is_equal, &ControlEnablement::enabled()) && !is_equal {
        match lin.deming_error {
            DemingErrorSpec::StandardDeviations { sd_x, sd_y } => state.toggle_memory.lin_deming_sds = Some((sd_x, sd_y)),
            DemingErrorSpec::VarianceRatio { lambda } => state.toggle_memory.lin_deming_lambda = Some(lambda),
            DemingErrorSpec::EqualError => {}
        }
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                l.deming_error = DemingErrorSpec::EqualError;
            }
        });
    }
    if form.modal_radio("edit.lin.deming.sds", tr(locale, "linear.deming_sds"), is_sds, &ControlEnablement::enabled()) && !is_sds {
        if let DemingErrorSpec::VarianceRatio { lambda } = lin.deming_error {
            state.toggle_memory.lin_deming_lambda = Some(lambda);
        }
        let (sd_x, sd_y) = state.toggle_memory.lin_deming_sds.unwrap_or((1.0, 1.0));
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                l.deming_error = DemingErrorSpec::StandardDeviations { sd_x, sd_y };
                l.deming_error_from_duplicates = false;
            }
        });
    }
    if let DemingErrorSpec::StandardDeviations { sd_x, sd_y } = lin.deming_error {
        form.horizontal_wrapped(|row| {
            if let Some(new_sd_x) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_lin_dem_sdx", sid),
                    widget_id: "edit.lin.deming.sd_x",
                    label: tr(locale, "linear.deming_sd_x"),
                    current: sd_x,
                    bounds: NumericBounds::StrictlyPositive,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::LinearRegression(l) = kind {
                        l.deming_error = DemingErrorSpec::StandardDeviations { sd_x: new_sd_x, sd_y };
                    }
                });
            }
            if let Some(new_sd_y) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_lin_dem_sdy", sid),
                    widget_id: "edit.lin.deming.sd_y",
                    label: tr(locale, "linear.deming_sd_y"),
                    current: sd_y,
                    bounds: NumericBounds::StrictlyPositive,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::LinearRegression(l) = kind {
                        l.deming_error = DemingErrorSpec::StandardDeviations { sd_x, sd_y: new_sd_y };
                    }
                });
            }
        });
        render_numeric_field_errors(form, state, &["edit.lin.deming.sd_x", "edit.lin.deming.sd_y"]);
    } else {
        state.numeric_field_errors.remove("edit.lin.deming.sd_x");
        state.numeric_field_errors.remove("edit.lin.deming.sd_y");
    }
    if form.modal_radio("edit.lin.deming.ratio", tr(locale, "linear.deming_variance_ratio"), is_ratio, &ControlEnablement::enabled()) && !is_ratio {
        if let DemingErrorSpec::StandardDeviations { sd_x, sd_y } = lin.deming_error {
            state.toggle_memory.lin_deming_sds = Some((sd_x, sd_y));
        }
        let lambda = state.toggle_memory.lin_deming_lambda.unwrap_or(1.0);
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                l.deming_error = DemingErrorSpec::VarianceRatio { lambda };
                l.deming_error_from_duplicates = false;
            }
        });
    }
    if let DemingErrorSpec::VarianceRatio { lambda } = lin.deming_error {
        form.horizontal_wrapped(|row| {
            if let Some(new_lambda) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_lin_dem_lambda", sid),
                    widget_id: "edit.lin.deming.lambda",
                    label: tr(locale, "linear.deming_lambda"),
                    current: lambda,
                    bounds: NumericBounds::StrictlyPositive,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::LinearRegression(l) = kind {
                        l.deming_error = DemingErrorSpec::VarianceRatio { lambda: new_lambda };
                    }
                });
            }
        });
        render_numeric_field_errors(form, state, &["edit.lin.deming.lambda"]);
    } else {
        state.numeric_field_errors.remove("edit.lin.deming.lambda");
    }
}

pub(super) fn render_simple_logistic_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    sl: &curvebook_doc::SimpleLogisticSpec,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let locale = tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title_with_tooltip(
        "Simple Logistic Regression (Binary Y in {0, 1})",
        "Model binary event probability as a logistic function of X and report odds ratios, ROC AUC, and classification metrics.",
    );
    form.check_list(
        [
            CheckItem::new("edit.sl.row_class", tr(locale, "simple_logistic.row_classification"), sl.emit_row_classification, true),
            CheckItem::new("edit.sl.conf_bands", tr(locale, "simple_logistic.confidence_bands"), sl.confidence_bands, false),
        ],
        |is_row_class| {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::SimpleLogisticRegression(s) = kind {
                    if is_row_class {
                        s.emit_row_classification = !sl.emit_row_classification;
                    } else {
                        s.confidence_bands = !sl.confidence_bands;
                    }
                }
            });
        },
    );
    form.horizontal_wrapped(|row| {
        if let Some(new_cut) = render_linear_numeric_input(
            row,
            state,
            &app.locale_preset,
            NumericInputSpec {
                salt: ("edit_sl_cutoff", sid),
                widget_id: "edit.sl.cutoff",
                label: tr(locale, "simple_logistic.cutoff"),
                current: sl.classification_cutoff,
                bounds: NumericBounds::OpenRange(0.0, 1.0),
            },
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::SimpleLogisticRegression(s) = kind {
                    s.classification_cutoff = new_cut;
                }
            });
        }
    });
    form.horizontal_wrapped(|row| {
        let min_enabled = sl.plot_x_min.is_some();
        if row.modal_checkbox("edit.sl.plot_x_min_toggle", tr(locale, "simple_logistic.plot_x_min"), min_enabled, &ControlEnablement::enabled()) {
            if let Some(v) = sl.plot_x_min {
                state.toggle_memory.sl_plot_x_min = Some(v);
            }
            let restored = state.toggle_memory.sl_plot_x_min.unwrap_or(0.0);
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::SimpleLogisticRegression(s) = kind {
                    s.plot_x_min = if min_enabled { None } else { Some(restored) };
                }
            });
        }
        if let Some(x_min) = sl.plot_x_min {
            if let Some(new_min) = render_checkbox_paired_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_sl_plot_xmin", sid),
                    widget_id: "edit.sl.plot_x_min",
                    label: tr(locale, "simple_logistic.plot_x_min"),
                    current: x_min,
                    bounds: NumericBounds::AnyFinite,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::SimpleLogisticRegression(s) = kind {
                        s.plot_x_min = Some(new_min);
                    }
                });
            }
        } else {
            state.numeric_field_errors.remove("edit.sl.plot_x_min");
        }
        let max_enabled = sl.plot_x_max.is_some();
        if row.modal_checkbox("edit.sl.plot_x_max_toggle", tr(locale, "simple_logistic.plot_x_max"), max_enabled, &ControlEnablement::enabled()) {
            if let Some(v) = sl.plot_x_max {
                state.toggle_memory.sl_plot_x_max = Some(v);
            }
            let restored = state.toggle_memory.sl_plot_x_max.unwrap_or(10.0);
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::SimpleLogisticRegression(s) = kind {
                    s.plot_x_max = if max_enabled { None } else { Some(restored) };
                }
            });
        }
        if let Some(x_max) = sl.plot_x_max {
            if let Some(new_max) = render_checkbox_paired_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_sl_plot_xmax", sid),
                    widget_id: "edit.sl.plot_x_max",
                    label: tr(locale, "simple_logistic.plot_x_max"),
                    current: x_max,
                    bounds: NumericBounds::AnyFinite,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::SimpleLogisticRegression(s) = kind {
                        s.plot_x_max = Some(new_max);
                    }
                });
            }
        } else {
            state.numeric_field_errors.remove("edit.sl.plot_x_max");
        }
    });
    render_numeric_field_errors(&mut form, state, &["edit.sl.cutoff", "edit.sl.plot_x_min", "edit.sl.plot_x_max"]);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

pub(super) fn render_glm_design(ui: &mut Ui, rcx: &mut crate::egui_shell::ShellRenderCtx<'_>, spec: &AnalysisSpec, glm: &curvebook_doc::GlmSpec) {
    let (mut form, intents) = rcx.split_form(ui);
    let locale = form.tokens.locale;
    form.section_title_with_tooltip(
        "Exponential Family & Link Function",
        "Choose the response distribution (Gaussian, Binomial, Poisson, Negative Binomial) and its link function.",
    );
    if let Some(fam) = form.radio_grid(
        [
            RadioItem::new("edit.glm.linear", "Gaussian (Identity link: Y = Xβ)", curvebook_doc::GlmFamily::Linear)
                .with_definition(glm_family_definition(locale, curvebook_doc::GlmFamily::Linear)),
            RadioItem::new("edit.glm.logistic", "Binomial Logistic (Logit link: odds ratios)", curvebook_doc::GlmFamily::Logistic)
                .with_definition(glm_family_definition(locale, curvebook_doc::GlmFamily::Logistic)),
            RadioItem::new("edit.glm.poisson", "Poisson Count (Log link: rate ratios)", curvebook_doc::GlmFamily::Poisson)
                .with_definition(glm_family_definition(locale, curvebook_doc::GlmFamily::Poisson)),
            RadioItem::new("edit.glm.negbin", tr(locale, "stat_params.glm.family.negbin"), curvebook_doc::GlmFamily::NegativeBinomial)
                .with_definition(glm_family_definition(locale, curvebook_doc::GlmFamily::NegativeBinomial)),
        ],
        |&f| glm.family == f,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::GeneralizedLinearModel(g) = kind {
                g.family = fam;
            }
        });
    }
    if form.modal_checkbox_with_definition(
        "edit.glm.compute_vif",
        "Compute Variance Inflation Factors (VIF)",
        glm.compute_vif,
        &ControlEnablement::enabled(),
        glm_vif_definition(locale),
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::GeneralizedLinearModel(g) = kind {
                g.compute_vif = !glm.compute_vif;
            }
        });
    }
}
