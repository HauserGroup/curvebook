use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;

use crate::UiApp;
use crate::egui_shell::power_studio::{apply_typed_allocation_ratio, apply_typed_effect_value};
use crate::error::UiError;
use crate::grid_view::parse_localized_number_input;
use crate::power_wizard::PowerField;
use crate::workspace_nav::ActiveWorkspacePane;

use super::editors::{InlineEditorTarget, TextFieldEditState};
use super::types::{UiEventOutcome, ViewportMetrics};

/// Declarative descriptor for a registered text-input widget ID.
struct TextWidgetFieldSpec {
    id: &'static str,
    clear_on_modal_close: bool,
    multiline: bool,
    info_notes: bool,
    edit_params_field: bool,
}

impl TextWidgetFieldSpec {
    const fn modal(id: &'static str) -> Self {
        Self { id, clear_on_modal_close: true, multiline: false, info_notes: false, edit_params_field: false }
    }

    const fn modal_multiline(id: &'static str) -> Self {
        Self { id, clear_on_modal_close: true, multiline: true, info_notes: false, edit_params_field: false }
    }

    const fn edit_params(id: &'static str, multiline: bool) -> Self {
        Self { id, clear_on_modal_close: true, multiline, info_notes: false, edit_params_field: true }
    }

    const fn workspace(id: &'static str, multiline: bool, info_notes: bool) -> Self {
        Self { id, clear_on_modal_close: false, multiline, info_notes, edit_params_field: false }
    }
}

/// Single declarative registry of text widget IDs, their multiline/info-notes flags,
/// modal-close clearing behavior, and `EditAnalysisParameters` buffer membership (`CB-1014`).
const TEXT_WIDGET_FIELDS: &[TextWidgetFieldSpec] = &[
    // Workspace / non-modal textboxes
    TextWidgetFieldSpec::workspace("formula_bar.input", false, false),
    TextWidgetFieldSpec::workspace("info.notes", true, true),
    TextWidgetFieldSpec::workspace("info.secondary.notes", true, true),
    TextWidgetFieldSpec::workspace("info.notes_editor", true, true),
    TextWidgetFieldSpec::workspace("secondary.info.notes_editor", true, true),
    TextWidgetFieldSpec::workspace("info.const.editor_value", false, false),
    TextWidgetFieldSpec::workspace("import_paste.input.csv", true, false),
    TextWidgetFieldSpec::workspace("import_paste.input.notes", true, false),
    TextWidgetFieldSpec::workspace("import_paste.input.plate_values", true, false),
    TextWidgetFieldSpec::workspace("edit.transform.constant_k", false, false),
    TextWidgetFieldSpec::workspace("edit.transform.simulate.x_min", false, false),
    TextWidgetFieldSpec::workspace("edit.transform.simulate.x_max", false, false),
    TextWidgetFieldSpec::workspace("edit.transform.simulate.row_count", false, false),
    TextWidgetFieldSpec::workspace("edit.transform.simulate.seed", false, false),
    TextWidgetFieldSpec::workspace("edit.transform.simulate.params", false, false),
    TextWidgetFieldSpec::workspace("edit.transform.random_sample.seed", false, false),
    TextWidgetFieldSpec::workspace("exclude.reason_tag", false, false),
    TextWidgetFieldSpec::workspace("fit.wr.x_min", false, false),
    TextWidgetFieldSpec::workspace("fit.wr.x_max", false, false),
    // Modal textboxes (cleared on dialog close)
    TextWidgetFieldSpec::modal("power.design.allocation_ratio"),
    TextWidgetFieldSpec::modal("power.standardized_effect"),
    TextWidgetFieldSpec::modal("power.within_pair_correlation"),
    TextWidgetFieldSpec::modal("power.alpha"),
    TextWidgetFieldSpec::modal("power.target_power"),
    TextWidgetFieldSpec::modal("format_points.color"),
    TextWidgetFieldSpec::modal("format_points.size_pt"),
    TextWidgetFieldSpec::modal("analyze.search"),
    TextWidgetFieldSpec::modal("analyze.transform.formula"),
    TextWidgetFieldSpec::modal("analyze.transform.filter_formula"),
    TextWidgetFieldSpec::modal("analyze.transform.selected_data_sets"),
    TextWidgetFieldSpec::modal("analyze.transform.baseline_columns"),
    TextWidgetFieldSpec::modal("analyze.expected_proportions"),
    TextWidgetFieldSpec::modal("analyze.fit.equation_id"),
    TextWidgetFieldSpec::modal_multiline("analyze.fit.custom_dsl"),
    // EditAnalysisParameters textboxes (also cleared on dialog close)
    TextWidgetFieldSpec::edit_params("edit.custom_title", false),
    TextWidgetFieldSpec::edit_params("edit.transform.formula", false),
    TextWidgetFieldSpec::edit_params("edit.transform.filter_formula", false),
    TextWidgetFieldSpec::edit_params("edit.transform.selected_data_sets", false),
    TextWidgetFieldSpec::edit_params("edit.transform.baseline_columns", false),
    TextWidgetFieldSpec::edit_params("edit.contingency.expected_proportions", false),
    TextWidgetFieldSpec::edit_params("edit.glm.predictor_columns", false),
    TextWidgetFieldSpec::edit_params("edit.cox.predictor_columns", false),
    TextWidgetFieldSpec::edit_params("edit.fit.model_id", false),
    TextWidgetFieldSpec::edit_params("edit.fit.custom_dsl", true),
    // Remaining modal textboxes
    TextWidgetFieldSpec::modal("import.title"),
    TextWidgetFieldSpec::modal("import.x_title"),
    TextWidgetFieldSpec::modal_multiline("import.tidy_csv"),
    TextWidgetFieldSpec::modal("import.group_col"),
    TextWidgetFieldSpec::modal("import.value_col"),
    TextWidgetFieldSpec::modal("import.x_col"),
    TextWidgetFieldSpec::modal("import.replicate_col"),
    TextWidgetFieldSpec::modal("create_graph.y_axis_title"),
    TextWidgetFieldSpec::modal("create_graph.title"),
    TextWidgetFieldSpec::modal("randomize.groups"),
    TextWidgetFieldSpec::modal("randomize.block_sizes"),
    TextWidgetFieldSpec::modal("randomize.title"),
    TextWidgetFieldSpec::modal("sample.title"),
    TextWidgetFieldSpec::modal("simulate.title"),
    TextWidgetFieldSpec::modal("simulate.column_name"),
    TextWidgetFieldSpec::modal("change_data.selected_data_sets"),
    TextWidgetFieldSpec::modal("hook.search_query"),
    TextWidgetFieldSpec::modal_multiline("exclude.note"),
    TextWidgetFieldSpec::modal("palette.query"),
    TextWidgetFieldSpec::modal("checkpoints.name"),
    TextWidgetFieldSpec::modal_multiline("checkpoints.note"),
    TextWidgetFieldSpec::modal_multiline("exclude.note_input"),
    TextWidgetFieldSpec::modal_multiline("page_layout.callout_input"),
    TextWidgetFieldSpec::modal("rand_groups.arms_input"),
    TextWidgetFieldSpec::modal("rand_groups.title_input"),
    TextWidgetFieldSpec::modal("rand_groups.seed"),
    TextWidgetFieldSpec::modal("rand_sample.seed"),
    TextWidgetFieldSpec::modal("sim_dist.seed"),
    TextWidgetFieldSpec::modal_multiline("fit.eq.custom_dsl"),
    TextWidgetFieldSpec::modal_multiline("fit.dsl.input"),
    TextWidgetFieldSpec::modal("fit.eq.search"),
    TextWidgetFieldSpec::modal("navigator.search_input"),
    TextWidgetFieldSpec::modal("hook.search_input"),
];

fn lookup_text_widget(wid: &str) -> Option<&'static TextWidgetFieldSpec> {
    TEXT_WIDGET_FIELDS.iter().find(|spec| spec.id == wid)
}

pub(crate) fn clear_inspector_axis_buffers(app: &mut UiApp) {
    for id in ["inspector.axes.min.input", "inspector.axes.max.input", "inspector.axes.interval.input", "inspector.axes.title.input"] {
        app.interaction.text_field_buffers.remove(id);
    }
}

/// Clear transient modal textbox buffers so stale values never bleed across separate dialog sessions.
pub fn clear_modal_text_buffers(app: &mut UiApp) {
    for spec in TEXT_WIDGET_FIELDS {
        if spec.clear_on_modal_close {
            app.interaction.text_field_buffers.remove(spec.id);
            app.interaction.info_notes_buffer_sheets.remove(spec.id);
        }
    }
}

pub(super) fn is_multiline_text_widget_id(wid: &str) -> bool {
    lookup_text_widget(wid).is_some_and(|spec| spec.multiline)
}

pub(super) fn is_info_notes_widget_id(wid: &str) -> bool {
    lookup_text_widget(wid).is_some_and(|spec| spec.info_notes)
}

pub(super) fn is_text_widget_id(wid: &str) -> bool {
    lookup_text_widget(wid).is_some()
        || wid.starts_with("fit.con.")
        || wid.starts_with("fit.init.")
        || wid.contains("search")
        || wid.contains("input")
}

fn resolve_info_sheet_for_textbox(app: &UiApp, wid: &str) -> Option<SheetId> {
    let doc = app.document();
    let is_secondary = wid == "info.secondary.notes" || wid == "secondary.info.notes_editor";
    let candidate = if app.split.enabled {
        let (prim, sec) = app.split.resolve_sheets(doc);
        if is_secondary { sec } else { prim }
    } else if is_secondary {
        None
    } else {
        doc.active_sheet_id.clone()
    };
    candidate.filter(|id| doc.info_sheet(id).is_some())
}

fn initial_text_for_widget(app: &UiApp, wid: &str) -> String {
    if is_info_notes_widget_id(wid) {
        if let Some(info_id) = resolve_info_sheet_for_textbox(app, wid)
            && let Some(info) = app.document().info_sheet(&info_id)
        {
            return info.notes_markdown.clone();
        }
        return String::new();
    }
    match wid {
        "formula_bar.input" => app.grid.formula_bar.input.clone(),
        "palette.query" => app.canvas_dialogs.command_palette.query.clone(),
        "navigator.search_input" => app.nav.search_query.clone(),
        "welcome.title.input" => app.nav.welcome.table_draft.title.clone(),
        "welcome.clone.title.input" => app.nav.welcome.clone_draft.options.title.clone(),
        "analyze.search" => app.canvas_dialogs.analyze.search_query.clone(),
        "hook.search_query" | "hook.search_input" => app.canvas_dialogs.hook_picker.search_query.clone(),
        "exclude.note" | "exclude.note_input" => app.canvas_dialogs.exclude_with_reason.note.clone(),
        "checkpoints.name" => app.canvas_dialogs.checkpoints.name_draft.clone(),
        "checkpoints.note" => app.canvas_dialogs.checkpoints.note_draft.clone(),
        "import.title" => app.grid.import_reshape.title.clone(),
        "import.x_title" => app.grid.import_reshape.x_title.clone(),
        "import.tidy_csv" => app.grid.import_reshape.tidy_csv.clone(),
        "import.group_col" => app.grid.import_reshape.group_col.clone(),
        "import.value_col" => app.grid.import_reshape.value_col.clone(),
        "import.x_col" => app.grid.import_reshape.x_col.clone().unwrap_or_default(),
        "import.replicate_col" => app.grid.import_reshape.replicate_col.clone().unwrap_or_default(),
        "create_graph.title" => app.canvas_dialogs.create_graph.graph_title.clone(),
        "create_graph.y_axis_title" => app.canvas_dialogs.create_graph.y_axis_title.clone(),
        "randomize.title" => app.canvas_dialogs.randomize_groups.title.clone(),
        "sample.title" => app.canvas_dialogs.random_sample_rows.title.clone(),
        "simulate.title" => app.canvas_dialogs.simulate_distributions.title.clone(),
        _ => String::new(),
    }
}

pub(super) fn ensure_text_field_buffer(app: &mut UiApp, wid: &str, initial: &str) {
    let info_notes_sheet = is_info_notes_widget_id(wid).then(|| resolve_info_sheet_for_textbox(app, wid)).flatten();
    if app.interaction.text_field_buffers.contains_key(wid) {
        if !is_info_notes_widget_id(wid) || app.interaction.info_notes_buffer_sheets.get(wid) == info_notes_sheet.as_ref() {
            return;
        }
        if app.interaction.pending_info_notes_commit.as_deref() == Some(wid) {
            flush_pending_info_notes(app, false);
        }
        app.interaction.text_field_buffers.remove(wid);
        app.interaction.info_notes_buffer_sheets.remove(wid);
    }
    let multiline = is_multiline_text_widget_id(wid);
    let seed = if !initial.is_empty() {
        initial.to_owned()
    } else if is_info_notes_widget_id(wid) {
        initial_text_for_widget(app, wid)
    } else {
        String::new()
    };
    app.interaction.text_field_buffers.insert(wid.to_owned(), TextFieldEditState::new(&seed, multiline));
    if let Some(sid) = info_notes_sheet {
        app.interaction.info_notes_buffer_sheets.insert(wid.to_owned(), sid);
    }
}

/// Apply typed text to a Power Wizard effect field with the rule its dialog row uses.
fn sync_power_effect_field(app: &mut UiApp, field: PowerField, text: &str) {
    let preset = app.locale_preset.clone();
    let pw = &mut app.canvas_dialogs.power_wizard;
    let outcome = apply_typed_effect_value(pw, field, text, &preset);
    let _ = pw.recalculate();
    let errors = &mut app.egui_views.power_studio.effect_input_errors;
    match outcome {
        Ok(()) => {
            errors.remove(&field.widget_prefix());
        }
        Err(reason) => {
            errors.insert(field.widget_prefix(), reason);
        }
    }
}

fn parse_usize_list_text(raw: &str) -> Option<Vec<usize>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Vec::new());
    }
    if trimmed.starts_with('[') {
        return serde_json::from_str::<Vec<usize>>(trimmed).ok();
    }
    let mut out = Vec::new();
    for tok in trimmed.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()) {
        out.push(tok.parse::<usize>().ok()?);
    }
    Some(out)
}

fn parse_f64_list_text(raw: &str, preset: &crate::i18n::LocalePreset) -> Option<Vec<f64>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Vec::new());
    }
    if trimmed.starts_with('[') {
        let parsed = serde_json::from_str::<Vec<f64>>(trimmed).ok()?;
        return parsed.iter().all(|v| v.is_finite()).then_some(parsed);
    }
    let sep = if preset.decimal_separator == ',' { ';' } else { ',' };
    let mut out = Vec::new();
    for tok in trimmed.split(|c: char| c == sep || c.is_whitespace()).filter(|s| !s.is_empty()) {
        let val = parse_localized_number_input(tok, preset).filter(|v| v.is_finite())?;
        out.push(val);
    }
    Some(out)
}

fn parse_math_preset_str(raw: &str) -> Result<Option<curvebook_doc::MathTransformPreset>, UiError> {
    use curvebook_doc::MathTransformPreset;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_ascii_lowercase()).collect();
    if matches!(compact.as_str(), "none" | "identity" | "null" | "x" | "y") {
        return Ok(None);
    }
    let norm: String = trimmed.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let preset = match (compact.as_str(), norm.as_str()) {
        (_, "log10" | "log10x" | "log10y" | "ylog10y" | "ylog10x" | "xlog10x") => MathTransformPreset::Log10,
        (_, "ln" | "lnx" | "lny" | "loge" | "ylny" | "ylnx" | "xlnx") => MathTransformPreset::Ln,
        (_, "log2" | "log2x" | "log2y" | "ylog2y" | "ylog2x" | "xlog2x") => MathTransformPreset::Log2,
        ("10^x" | "10^y" | "10**x" | "10**y", _) | (_, "exp10" | "exp10x" | "exp10y" | "10powx" | "10powy") => MathTransformPreset::Exp10,
        ("e^x" | "e^y", _) | (_, "exp" | "expx" | "expy" | "epowx" | "epowy") => MathTransformPreset::Exp,
        ("1/x" | "1/y", _) | (_, "reciprocal" | "reciprocalx" | "reciprocaly") => MathTransformPreset::Reciprocal,
        (_, "sqrt" | "sqrtx" | "sqrty") => MathTransformPreset::Sqrt,
        ("x^2" | "y^2" | "x*x" | "y*y" | "x**2" | "y**2", _) | (_, "square" | "squarex" | "squarey") => MathTransformPreset::Square,
        (_, "logit" | "logitx" | "logity") => MathTransformPreset::Logit,
        (_, "probit" | "probitx" | "probity") => MathTransformPreset::Probit,
        (_, "arcsinsqrt" | "arcsinsqrtx" | "arcsinsqrty") => MathTransformPreset::ArcsinSqrt,
        _ => return Err(UiError::InvalidParam(format!("unknown math transform preset `{raw}`"))),
    };
    Ok(Some(preset))
}

fn apply_transform_formula_str(
    raw: &str,
    x_slot: &mut Option<curvebook_doc::MathTransformPreset>,
    y_slot: &mut Option<curvebook_doc::MathTransformPreset>,
) -> Result<(), UiError> {
    for part in raw.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((lhs, rhs)) = part.split_once('=') {
            let axis = lhs.trim().to_ascii_lowercase();
            let parsed = parse_math_preset_str(rhs)?;
            match axis.as_str() {
                "x" | "x_transform" => *x_slot = parsed,
                "y" | "y_transform" => *y_slot = parsed,
                _ => return Err(UiError::InvalidParam(format!("unsupported transform formula target `{lhs}`"))),
            }
        } else {
            *y_slot = parse_math_preset_str(part)?;
        }
    }
    Ok(())
}

fn is_valid_point_color_str(raw: &str) -> bool {
    let trimmed = raw.trim();
    if matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "black" | "white" | "transparent" | "red" | "blue" | "green" | "orange" | "purple" | "teal" | "gray" | "grey"
    ) {
        return true;
    }
    let hex = trimmed.trim_prefix('#');
    hex.is_ascii() && (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Buffered edits stay in `text_field_buffers`; the engine command is committed on blur or
/// before another command runs (`CB-1004`, `F23`).
fn sync_info_notes_text_field(app: &mut UiApp, fid: &str, _text: &str) {
    let sheet_id = app.interaction.info_notes_buffer_sheets.get(fid).cloned().or_else(|| resolve_info_sheet_for_textbox(app, fid));
    if let Some(ref sid) = sheet_id {
        app.interaction.info_notes_buffer_sheets.insert(fid.to_owned(), sid.clone());
    }
    app.interaction.pending_info_notes_commit = Some(fid.to_owned());
    app.interaction.pending_info_notes_sheet_id = sheet_id;
}

/// Commit pending buffered info-notes edits to the engine, surfacing failures as a notice.
/// When `keep_if_focused` is set, an edit stays buffered while its widget still has focus
/// on the same originating InfoSheet (`F23`).
pub(crate) fn flush_pending_info_notes(app: &mut UiApp, keep_if_focused: bool) {
    let Some(fid) = app.interaction.pending_info_notes_commit.clone() else {
        return;
    };
    let recorded_sheet = app.interaction.pending_info_notes_sheet_id.clone().or_else(|| app.interaction.info_notes_buffer_sheets.get(&fid).cloned());
    let current_sheet = resolve_info_sheet_for_textbox(app, &fid);
    let target_changed = recorded_sheet.is_some() && recorded_sheet != current_sheet;
    if keep_if_focused && !target_changed && app.focus_widget_id.as_deref() == Some(fid.as_str()) {
        return;
    }
    app.interaction.pending_info_notes_commit = None;
    app.interaction.pending_info_notes_sheet_id = None;
    let text = if target_changed {
        app.interaction.info_notes_buffer_sheets.remove(&fid);
        app.interaction.text_field_buffers.remove(&fid).map(|b| b.text)
    } else {
        app.interaction.text_field_buffers.get(&fid).map(|b| b.text.clone())
    };
    let Some(text) = text else {
        return;
    };
    let Some(info_id) = recorded_sheet.or(current_sheet) else {
        return;
    };
    if app.document().info_sheet(&info_id).is_some_and(|s| s.notes_markdown != text) {
        let intent = crate::workspace_nav::build_set_info_notes_command(&info_id, &text, false);
        if let Err(err) = app.execute_command(&intent.command_id, intent.params) {
            app.canvas_dialogs.publish_notice(crate::dialogs_canvas::NoticeSeverity::Error, format!("Could not save notes: {err}"), None, None);
        }
    }
}

fn sync_edit_params_text_field(app: &mut UiApp, fid: &str, text: &str) {
    use curvebook_doc::{AnalysisKind, MultivariateSpec, SurvivalAnalysisSpec, TransformAnalysisSpec};
    let ep = &mut app.shell.canvas_dialogs.edit_params;
    match fid {
        "edit.custom_title" => {
            let _ = ep.set_custom_title((!text.is_empty()).then(|| text.to_owned()));
        }
        "edit.transform.selected_data_sets" => {
            let Some(cols) = parse_usize_list_text(text) else {
                return;
            };
            let is_pca = ep.draft.as_ref().is_some_and(|s| matches!(s.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { .. })));
            if is_pca {
                ep.mv_corr.pca_predictors.clone_from(&cols);
                ep.mv_corr.clear_overlapping_pcr_outcome(&[]);
            }
            if let Some(spec) = &mut ep.draft {
                spec.selected_data_sets = cols;
                if let AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) = &mut spec.kind {
                    *pcr_outcome_column = ep.mv_corr.pcr_outcome_column;
                }
            }
        }
        "edit.transform.formula" | "edit.transform.filter_formula" => {
            let trimmed = text.trim();
            let opt_str = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            let mut changed = false;
            if let Some(spec) = &mut ep.draft {
                let mut kind = spec.kind.clone();
                match &mut kind {
                    AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, .. })
                        if fid == "edit.transform.formula" && !trimmed.is_empty() =>
                    {
                        if apply_transform_formula_str(trimmed, x_transform, y_transform).is_ok() {
                            changed = true;
                        }
                    }
                    AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, .. }) => {
                        *filter_formula = opt_str;
                        changed = true;
                    }
                    _ => {}
                }
                if changed {
                    spec.update_kind(kind);
                }
            }
            if changed {
                ep.sync_rule_flags_from_kind();
            }
        }
        "edit.transform.baseline_columns" => {
            let Some(cols) = parse_usize_list_text(text) else {
                return;
            };
            if let Some(spec) = &mut ep.draft {
                let mut kind = spec.kind.clone();
                if let AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, .. }) = &mut kind {
                    *baseline_columns = cols;
                    spec.update_kind(kind);
                    ep.sync_rule_flags_from_kind();
                }
            }
        }
        "edit.contingency.expected_proportions" => {
            let props = if text.trim().is_empty() {
                None
            } else {
                let Some(vals) = parse_f64_list_text(text, &app.shell.locale_preset) else {
                    return;
                };
                Some(vals)
            };
            if let Some(spec) = &mut ep.draft
                && let AnalysisKind::Contingency(mut c) = spec.kind.clone()
            {
                c.expected_proportions = props;
                spec.update_kind(AnalysisKind::Contingency(c));
                ep.sync_rule_flags_from_kind();
            }
        }
        "edit.glm.predictor_columns" => {
            let Some(cols) = parse_usize_list_text(text) else {
                return;
            };
            if let Some(spec) = &mut ep.draft
                && let AnalysisKind::GeneralizedLinearModel(mut glm) = spec.kind.clone()
            {
                glm.predictor_columns = cols;
                spec.update_kind(AnalysisKind::GeneralizedLinearModel(glm));
                ep.sync_rule_flags_from_kind();
            }
        }
        "edit.cox.predictor_columns" => {
            let Some(cols) = parse_usize_list_text(text) else {
                return;
            };
            if let Some(spec) = &mut ep.draft {
                let mut kind = spec.kind.clone();
                if let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { predictor_columns, .. }) = &mut kind {
                    *predictor_columns = cols;
                    spec.update_kind(kind);
                    ep.sync_rule_flags_from_kind();
                }
            }
        }
        "edit.fit.model_id" => {
            let trimmed = text.trim();
            if !trimmed.is_empty()
                && let Some(spec) = &mut ep.draft
                && let AnalysisKind::NonlinearRegression(mut fit) = spec.kind.clone()
            {
                fit.equation_id = trimmed.to_owned();
                spec.update_kind(AnalysisKind::NonlinearRegression(fit));
                ep.sync_rule_flags_from_kind();
            }
        }
        "edit.fit.custom_dsl" => {
            let trimmed = text.trim();
            if let Some(spec) = &mut ep.draft
                && let AnalysisKind::NonlinearRegression(mut fit) = spec.kind.clone()
            {
                fit.custom_dsl = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                spec.update_kind(AnalysisKind::NonlinearRegression(fit));
                ep.sync_rule_flags_from_kind();
            }
        }
        _ => {}
    }
}

/// Flush any buffered `EditAnalysisParameters` textbox edits into `edit_params`.
pub fn sync_edit_params_text_buffers(app: &mut UiApp) {
    for spec in TEXT_WIDGET_FIELDS {
        if spec.edit_params_field
            && let Some(text) = app.interaction.text_field_buffers.get(spec.id).map(|b| b.text.clone())
        {
            sync_edit_params_text_field(app, spec.id, &text);
        }
    }
}

fn sync_power_or_format_points_text_field(app: &mut UiApp, fid: &str, text: &str) -> bool {
    match fid {
        "power.design.allocation_ratio" => {
            let preset = app.locale_preset.clone();
            let pw = &mut app.canvas_dialogs.power_wizard;
            let outcome = apply_typed_allocation_ratio(pw, text, &preset);
            let _ = pw.recalculate();
            let errors = &mut app.egui_views.power_studio.effect_input_errors;
            match outcome {
                Ok(()) => {
                    errors.remove("power.design.allocation_ratio");
                }
                Err(reason) => {
                    errors.insert("power.design.allocation_ratio".to_owned(), reason);
                }
            }
            true
        }
        "power.standardized_effect" => {
            sync_power_effect_field(app, PowerField::StandardizedEffect, text);
            true
        }
        "power.within_pair_correlation" => {
            sync_power_effect_field(app, PowerField::Correlation, text);
            true
        }
        "power.alpha" | "power.target_power" => {
            if let Some(val) = parse_localized_number_input(text.trim(), &app.locale_preset).filter(|v| v.is_finite()) {
                let pw = &mut app.canvas_dialogs.power_wizard;
                if fid == "power.alpha" {
                    pw.alpha = val;
                } else {
                    pw.target_power = val;
                }
                let _ = pw.recalculate();
            }
            true
        }
        "format_points.color" => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                app.canvas_dialogs.format_points.color = None;
            } else if is_valid_point_color_str(trimmed) {
                app.canvas_dialogs.format_points.color = Some(trimmed.to_owned());
            }
            true
        }
        "format_points.size_pt" => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                app.canvas_dialogs.format_points.size_pt = None;
            } else if let Some(val) = parse_localized_number_input(trimmed, &app.locale_preset).filter(|v| v.is_finite() && *v > 0.0) {
                app.canvas_dialogs.format_points.size_pt = Some(val.clamp_or_lo(1.0, 36.0));
            }
            true
        }
        _ => false,
    }
}

fn sync_modal_text_field(app: &mut UiApp, fid: &str, text: &str) -> bool {
    if sync_power_or_format_points_text_field(app, fid, text) {
        return true;
    }
    if lookup_text_widget(fid).is_some_and(|spec| spec.edit_params_field) {
        sync_edit_params_text_field(app, fid, text);
        return true;
    }
    match fid {
        "analyze.transform.formula" | "analyze.transform.filter_formula" => {
            let trimmed = text.trim();
            let az = &mut app.canvas_dialogs.analyze;
            if trimmed.is_empty() {
                az.transform_formula = None;
            } else {
                az.transform_formula = Some(trimmed.to_owned());
                if az.selected_entry_id.as_deref() != Some("transform.select") {
                    let _ = apply_transform_formula_str(trimmed, &mut az.transform_x, &mut az.transform_y);
                }
            }
        }
        "analyze.fit.custom_dsl" => {
            let trimmed = text.trim();
            app.canvas_dialogs.analyze.custom_dsl = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        }
        "analyze.fit.equation_id" => app.canvas_dialogs.analyze.equation_id = text.to_owned(),
        "analyze.transform.selected_data_sets" => {
            if let Some(cols) = parse_usize_list_text(text) {
                let az = &mut app.canvas_dialogs.analyze;
                az.selected_data_sets = cols.clone();
                if matches!(az.selected_entry_id.as_deref(), Some("stats.pca" | "stats.pcr" | "pca" | "pcr")) {
                    az.set_pca_predictors(cols);
                } else {
                    for cand in &mut az.variable_candidates {
                        cand.selected = az.selected_data_sets.contains(&cand.col_index);
                    }
                }
            }
        }
        "analyze.transform.baseline_columns" => {
            if let Some(cols) = parse_usize_list_text(text) {
                app.canvas_dialogs.analyze.baseline_columns = cols;
            }
        }
        "analyze.expected_proportions" => {
            if let Some(vals) = parse_f64_list_text(text, &app.locale_preset).filter(|v| !v.is_empty()) {
                app.canvas_dialogs.analyze.contingency_expected_proportions = Some(vals);
            }
        }
        "import.title" => app.grid.import_reshape.title = text.to_owned(),
        "import.x_title" => app.grid.import_reshape.x_title = text.to_owned(),
        "import.tidy_csv" => app.grid.import_reshape.tidy_csv = text.to_owned(),
        "import.group_col" => app.grid.import_reshape.group_col = text.to_owned(),
        "import.value_col" => app.grid.import_reshape.value_col = text.to_owned(),
        "import.x_col" => {
            let t = text.trim();
            app.grid.import_reshape.x_col = (!t.is_empty()).then(|| t.to_owned());
        }
        "import.replicate_col" => {
            let t = text.trim();
            app.grid.import_reshape.replicate_col = (!t.is_empty()).then(|| t.to_owned());
        }
        "create_graph.y_axis_title" => app.canvas_dialogs.create_graph.y_axis_title = text.to_owned(),
        "create_graph.title" => app.canvas_dialogs.create_graph.graph_title = text.to_owned(),
        "simulate.title" => {
            let t = text.trim();
            if !t.is_empty() {
                app.canvas_dialogs.simulate_distributions.title = t.to_owned();
            }
        }
        "simulate.column_name" => {
            let t = text.trim();
            if !t.is_empty()
                && let Some(col0) = app.canvas_dialogs.simulate_distributions.columns.first_mut()
            {
                col0.name = t.to_owned();
            }
        }
        "sim_dist.seed" => {
            if let Ok(seed) = text.trim().parse::<u64>() {
                app.canvas_dialogs.simulate_distributions.seed = seed;
            }
        }
        "rand_groups.seed" => {
            if let Ok(seed) = text.trim().parse::<u64>() {
                app.canvas_dialogs.randomize_groups.seed = seed;
            }
        }
        "rand_sample.seed" => {
            if let Ok(seed) = text.trim().parse::<u64>() {
                app.canvas_dialogs.random_sample_rows.seed = seed;
            }
        }
        "sample.title" => {
            let t = text.trim();
            if !t.is_empty() {
                app.canvas_dialogs.random_sample_rows.title = t.to_owned();
            }
        }
        "randomize.groups" => {
            let _ = app.canvas_dialogs.randomize_groups.set_groups_from_str(text);
        }
        "randomize.block_sizes" => {
            if let Some(cols) = parse_usize_list_text(text).filter(|c| !c.is_empty() && !c.contains(&0)) {
                app.canvas_dialogs.randomize_groups.block_sizes = cols;
            }
        }
        "randomize.title" => app.canvas_dialogs.randomize_groups.title = text.to_owned(),
        "change_data.selected_data_sets" => {
            if let Some(cols) = parse_usize_list_text(text) {
                app.canvas_dialogs.change_data.selected_data_sets = cols;
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn sync_focused_text_field(app: &mut UiApp, fid: &str) {
    let text = app.interaction.text_field_buffers.get(fid).map(|b| b.text.clone()).unwrap_or_default();
    if fid.starts_with("import_paste.input.") {
        crate::import_state::on_text_field_changed(app, fid, &text);
        return;
    }
    if let Some(field) = fid.strip_suffix(".input").and_then(PowerField::from_widget_prefix) {
        sync_power_effect_field(app, field, &text);
        return;
    }
    if is_info_notes_widget_id(fid) {
        sync_info_notes_text_field(app, fid, &text);
        return;
    }
    if sync_modal_text_field(app, fid, &text) {
        return;
    }
    match fid {
        "palette.query" => app.canvas_dialogs.command_palette.query = text,
        "formula_bar.input" => {
            app.shell.grid.formula_bar.set_input(&text, None, app.session.document());
        }
        "analyze.search" => app.canvas_dialogs.analyze.search_query = text,
        "navigator.search_input" => app.nav.search_query = text,
        "welcome.title.input" => app.nav.welcome.table_draft.title = text,
        "welcome.clone.title.input" => app.nav.welcome.clone_draft.options.title = text,
        "hook.search_query" | "hook.search_input" => app.canvas_dialogs.hook_picker.search_query = text,
        "exclude.note" | "exclude.note_input" => app.canvas_dialogs.exclude_with_reason.note = text,
        "checkpoints.name" => app.canvas_dialogs.checkpoints.name_draft = text,
        "checkpoints.note" => app.canvas_dialogs.checkpoints.note_draft = text,
        "page_layout.callout_input" => app.canvas_dialogs.page_layout.new_callout_markdown = text,
        "rand_groups.arms_input" => {
            let _ = app.canvas_dialogs.randomize_groups.set_groups_from_str(&text);
        }
        "rand_groups.title_input" => app.canvas_dialogs.randomize_groups.title = text,
        "mv_formula.name.input" => {
            app.grid.formula_bar.target_title = text;
            app.grid.formula_bar.target_title_edited = true;
        }
        "inspector.axes.title.input" | "inspector.mv.color_clamp_min.input" | "inspector.mv.color_clamp_max.input" => {}
        _ => {}
    }
}

pub(super) fn handle_text_input(app: &mut UiApp, metrics: ViewportMetrics, text: &str) -> UiEventOutcome {
    if text.is_empty() {
        return UiEventOutcome { handled: false, action: String::from("text_input_ignored"), ..Default::default() };
    }
    let modal_open = app.has_open_modal();
    if !modal_open && app.inline_editor.active {
        app.inline_editor.insert_text(text);
        if matches!(app.inline_editor.target, Some(InlineEditorTarget::GridCell { .. } | InlineEditorTarget::GridXCell { .. })) {
            app.grid.tool.editing_buffer = Some(app.inline_editor.buffer.clone());
        }
        return UiEventOutcome { handled: true, action: String::from("inline_edit.text_input"), ..Default::default() };
    }
    if let Some(fid) = app.focus_widget_id.clone()
        && is_text_widget_id(&fid)
    {
        let _ = metrics;
        ensure_text_field_buffer(app, &fid, "");
        if let Some(buf) = app.interaction.text_field_buffers.get_mut(&fid) {
            buf.insert_text(text);
        }
        sync_focused_text_field(app, &fid);
        return UiEventOutcome { handled: true, action: format!("textbox.text_input:{fid}"), ..Default::default() };
    }
    if !modal_open
        && !app.nav.welcome.open
        && !app.nav.gallery.open
        && !app.egui_views.launcher_open
        && app.nav.active_pane == ActiveWorkspacePane::MainCanvasOrGrid
        && super::keyboard::resolve_data_sheet_for_shortcut(app).is_some()
    {
        let grid_out = crate::grid_view::handle_grid_text_input(app, text);
        if grid_out.handled {
            return grid_out;
        }
    }
    UiEventOutcome { handled: false, action: String::from("text_input_ignored"), ..Default::default() }
}

#[cfg(test)]
mod info_notes_isolation_tests {
    use curvebook_doc::SheetId;
    use serde_json::json;

    use super::*;

    #[test]
    fn f23_buffered_info_notes_commit_only_to_originating_sheet_and_never_bleed() {
        let mut app = UiApp::new();
        app.execute_command("info.create", json!({ "sheet_id": "info-1", "title": "Info 1" })).expect("info-1");
        app.execute_command("info.create", json!({ "sheet_id": "info-2", "title": "Info 2" })).expect("info-2");
        app.execute_command("info.setNote", json!({ "sheet_id": "info-2", "text": "Original Info 2" })).expect("seed info-2");
        app.execute_command("sheet.select", json!({ "sheet_id": "info-1" })).expect("select info-1");

        let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);
        app.focus_widget_id = Some(String::from("info.notes"));
        let out1 = handle_text_input(&mut app, metrics, "Draft for Info 1");
        assert!(out1.handled);
        assert_eq!(app.interaction.pending_info_notes_sheet_id, Some(SheetId::new("info-1")));

        // Switch active sheet to Info 2 BEFORE flush runs (even if focus_widget_id still says "info.notes").
        app.execute_command("sheet.select", json!({ "sheet_id": "info-2" })).expect("select info-2");
        flush_pending_info_notes(&mut app, true);

        assert_eq!(
            app.document().info_sheet(&SheetId::new("info-1")).map(|s| s.notes_markdown.as_str()),
            Some("Draft for Info 1"),
            "F23: pending notes must commit to originating info-1"
        );
        assert_eq!(
            app.document().info_sheet(&SheetId::new("info-2")).map(|s| s.notes_markdown.as_str()),
            Some("Original Info 2"),
            "F23: switching to info-2 must NOT overwrite info-2 with info-1's buffered notes"
        );

        // Next keystroke in info-2 must seed from info-2 ("Original Info 2"), never from info-1.
        app.focus_widget_id = Some(String::from("info.notes"));
        let out2 = handle_text_input(&mut app, metrics, " + edit");
        assert!(out2.handled);
        flush_pending_info_notes(&mut app, false);
        assert_eq!(
            app.document().info_sheet(&SheetId::new("info-2")).map(|s| s.notes_markdown.as_str()),
            Some("Original Info 2 + edit"),
            "F23: info-2 must append to its own notes, not info-1's stale buffer"
        );
        assert_eq!(
            app.document().info_sheet(&SheetId::new("info-1")).map(|s| s.notes_markdown.as_str()),
            Some("Draft for Info 1"),
            "F23: editing info-2 must leave info-1 untouched"
        );
    }
}
