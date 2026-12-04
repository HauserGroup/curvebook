//! Linear / Deming Regression, Simple Logistic Regression, and shared numeric input helpers.

use curvebook_doc::{AnalysisKind, AnalysisSpec, DemingErrorSpec, SheetId};
use egui::{Id, Ui, Vec2};

use crate::UiApp;
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, tr};
use crate::modal_predicates::ControlEnablement;

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, edit_analysis_draft};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};

use super::StatsModalsEguiState;
use super::helpers::render_dataset_checklist;

#[derive(Clone, Copy)]
pub(super) enum NumericBounds {
    AnyFinite,
    NonNegative,
    Positive,
    OpenRange(f64, f64),
    ClosedRange(f64, f64),
}

pub(super) struct NumericInputSpec<'a> {
    pub(super) salt: (&'a str, &'a str),
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) current: f64,
    pub(super) bounds: NumericBounds,
}

fn format_locale_f64(value: f64, locale_preset: &LocalePreset) -> String {
    let norm = if value == 0.0 { 0.0 } else { value };
    let text = format!("{norm}");
    if locale_preset.decimal_separator != '.' { text.replace('.', &locale_preset.decimal_separator.to_string()) } else { text }
}

fn validate_numeric_draft(raw: &str, locale_preset: &LocalePreset, bounds: NumericBounds, label: &str) -> Result<f64, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label}: enter a finite number."));
    }
    let Some(parsed) = parse_localized_number_input(trimmed, locale_preset).filter(|v| v.is_finite()) else {
        return Err(format!("{label}: invalid number `{trimmed}`."));
    };
    match bounds {
        NumericBounds::AnyFinite => Ok(parsed),
        NumericBounds::NonNegative => {
            if parsed >= 0.0 {
                Ok(parsed)
            } else {
                Err(format!("{label}: value must be >= 0."))
            }
        }
        NumericBounds::Positive => {
            if parsed > 0.0 {
                Ok(parsed)
            } else {
                Err(format!("{label}: value must be > 0."))
            }
        }
        NumericBounds::OpenRange(lo, hi) => {
            if parsed > lo && parsed < hi {
                Ok(parsed)
            } else {
                Err(format!("{label}: value must be strictly between {lo} and {hi}."))
            }
        }
        NumericBounds::ClosedRange(lo, hi) => {
            if parsed >= lo && parsed <= hi {
                Ok(parsed)
            } else {
                Err(format!("{label}: value must be between {lo} and {hi}."))
            }
        }
    }
}

pub(super) fn render_linear_numeric_input(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    locale_preset: &LocalePreset,
    input: NumericInputSpec<'_>,
) -> Option<f64> {
    let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
    let key = Id::unique((input.salt.0, session_tag, state.open_generation, input.salt.1));
    let canonical = format_locale_f64(input.current, locale_preset);
    let mut draft: String = form.ui.ctx().data(|d| d.get_temp(key)).unwrap_or_else(|| canonical.clone());
    let mut updated = None;
    let err_label = if input.label.is_empty() { input.widget_id } else { input.label };
    if !input.label.is_empty() {
        form.ui.label(input.label);
    }
    let resp = crate::egui_shell::ui_kit::input_border_scope(form.ui, form.tokens, |ui| {
        ui.add_sized(Vec2::new(72.0, 24.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut draft).id(key))
    });
    form.record_visible(&resp, input.widget_id, "textbox", input.label, None, Some(serde_json::json!(draft)), true, None);
    if resp.changed() {
        form.ui.ctx().data_mut(|d| d.insert_temp(key, draft.clone()));
        match validate_numeric_draft(&draft, locale_preset, input.bounds, err_label) {
            Ok(parsed) => {
                state.numeric_field_errors.remove(input.widget_id);
                updated = Some(parsed);
            }
            Err(err) => {
                state.numeric_field_errors.insert(input.widget_id.to_owned(), err);
            }
        }
    } else if resp.has_focus() || resp.lost_focus() {
        match validate_numeric_draft(&draft, locale_preset, input.bounds, err_label) {
            Ok(parsed) => {
                state.numeric_field_errors.remove(input.widget_id);
                if (parsed - input.current).abs() > 1e-12 {
                    updated = Some(parsed);
                }
            }
            Err(err) => {
                state.numeric_field_errors.insert(input.widget_id.to_owned(), err);
            }
        }
    } else if let Err(err) = validate_numeric_draft(&draft, locale_preset, input.bounds, err_label) {
        state.numeric_field_errors.insert(input.widget_id.to_owned(), err);
    } else {
        state.numeric_field_errors.remove(input.widget_id);
        if draft != canonical {
            form.ui.ctx().data_mut(|d| d.insert_temp(key, canonical));
        }
    }
    updated
}

pub(super) fn render_numeric_field_errors(form: &mut FormCtx<'_>, state: &StatsModalsEguiState, widget_ids: &[&str]) {
    for &wid in widget_ids {
        if let Some(err) = state.numeric_field_errors.get(wid) {
            form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.link_red)).wrap().selectable(true));
        }
    }
}

pub(super) fn render_optional_numeric_input(
    form: &mut FormCtx<'_>,
    salt: (&str, &str),
    widget_id: &str,
    label: &str,
    hint: &str,
    current: Option<f64>,
) -> Option<Option<f64>> {
    let key = Id::unique(salt);
    let mut draft: String = form.ui.ctx().data(|d| d.get_temp(key)).unwrap_or_else(|| current.map_or_else(String::new, |v| format!("{v}")));
    let mut updated = None;
    if !label.is_empty() {
        form.ui.label(label);
    }
    let resp = crate::egui_shell::ui_kit::input_border_scope(form.ui, form.tokens, |ui| {
        ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut draft).id(key).hint_text(hint).desired_width(82.0))
    });
    form.record_visible(&resp, widget_id, "textbox", label, None, Some(serde_json::json!(draft)), true, None);
    if resp.changed() {
        form.ui.ctx().data_mut(|d| d.insert_temp(key, draft.clone()));
        let trimmed = draft.trim();
        if trimmed.is_empty() {
            updated = Some(None);
        } else if let Ok(parsed) = trimmed.replace(',', ".").parse::<f64>()
            && parsed.is_finite()
        {
            updated = Some(Some(parsed));
        }
    } else if !resp.has_focus() {
        let canonical = current.map_or_else(String::new, |v| format!("{v}"));
        if draft != canonical {
            form.ui.ctx().data_mut(|d| d.insert_temp(key, canonical));
        }
    }
    updated
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_linear_regression_design(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    lin: &curvebook_doc::LinearRegressionSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let doc = app.document();
    let locale = tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title("Regression Model");
    if let Some(deming) = form.radio_grid(
        [
            RadioItem::new("edit.lin.ols", "Ordinary Least Squares (Model I)", false),
            RadioItem::new("edit.lin.deming", "Deming Model II (Error in both X and Y)", true),
        ],
        |&val| lin.deming_model_ii == val,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                l.deming_model_ii = deming;
                if deming {
                    l.force_through_origin = false;
                    l.fixed_point = None;
                    l.standard_addition = false;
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
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                if lin.fixed_point.is_some() {
                    l.fixed_point = None;
                } else {
                    l.fixed_point = Some((0.0, 0.0));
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
                .with_enablement(ols_only_en),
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
    form.section_title(tr(locale, "linear.deming_error_section"));
    let is_equal = matches!(lin.deming_error, DemingErrorSpec::EqualError);
    let is_sds = matches!(lin.deming_error, DemingErrorSpec::StandardDeviations { .. });
    let is_ratio = matches!(lin.deming_error, DemingErrorSpec::VarianceRatio { .. });

    if form.modal_radio("edit.lin.deming.equal", tr(locale, "linear.deming_equal_error"), is_equal, &ControlEnablement::enabled()) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind {
                l.deming_error = DemingErrorSpec::EqualError;
            }
        });
    }
    if form.modal_radio("edit.lin.deming.sds", tr(locale, "linear.deming_sds"), is_sds, &ControlEnablement::enabled()) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind
                && !matches!(l.deming_error, DemingErrorSpec::StandardDeviations { .. })
            {
                l.deming_error = DemingErrorSpec::StandardDeviations { sd_x: 1.0, sd_y: 1.0 };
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
                    bounds: NumericBounds::Positive,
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
                    bounds: NumericBounds::Positive,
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
    if form.modal_radio("edit.lin.deming.ratio", tr(locale, "linear.deming_variance_ratio"), is_ratio, &ControlEnablement::enabled()) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::LinearRegression(l) = kind
                && !matches!(l.deming_error, DemingErrorSpec::VarianceRatio { .. })
            {
                l.deming_error = DemingErrorSpec::VarianceRatio { lambda: 1.0 };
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
                    bounds: NumericBounds::Positive,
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

#[allow(clippy::too_many_arguments)]
pub(super) fn render_simple_logistic_design(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    sl: &curvebook_doc::SimpleLogisticSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let doc = app.document();
    let locale = tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title("Simple Logistic Regression (Binary Y in {0, 1})");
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
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::SimpleLogisticRegression(s) = kind {
                    s.plot_x_min = if min_enabled { None } else { Some(0.0) };
                }
            });
        }
        if let Some(x_min) = sl.plot_x_min {
            if let Some(new_min) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_sl_plot_xmin", sid),
                    widget_id: "edit.sl.plot_x_min",
                    label: "",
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
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::SimpleLogisticRegression(s) = kind {
                    s.plot_x_max = if max_enabled { None } else { Some(10.0) };
                }
            });
        }
        if let Some(x_max) = sl.plot_x_max {
            if let Some(new_max) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_sl_plot_xmax", sid),
                    widget_id: "edit.sl.plot_x_max",
                    label: "",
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
