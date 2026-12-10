//! Reactive data transformation, normalization, baseline removal, MV filter/transform,
//! extract & rearrange, and exclusion-with-reason modals in `egui 0.37` (`R15.4`,
//! `gui-layout-spec.md` §8.6).

mod exclude_reason;
mod extract;
mod helpers;
mod mv_filter;
mod normalize;
mod prune_rows;
mod random_sample;
mod remove_baseline;
mod simulate;
mod state;
mod transform_values;
mod transpose;

#[cfg(test)]
mod tests;

use curvebook_doc::{
    AnalysisKind, BaselineOperation, DataSheet, DerivedColumnFormula, NormalizeAnchor, SimulationNoise, TableKind, TransformAnalysisSpec,
};
use curvebook_math::SafeClamp;
use egui::{Context, Key, Modifiers, RichText, Ui};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;

use super::inspect_bridge::{ModalCaptureSpec, finalize_egui_modal_response};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};

use extract::{render_extract_and_rearrange_body, resolve_extract_selected_cols, supports_mv_role_pivot};
use helpers::{TransformModalCtx, format_draft_f64};
use mv_filter::render_mv_filter_transform_body;
use normalize::render_normalize_body;
use prune_rows::render_prune_rows_body;
use random_sample::{render_random_sample_body, validate_and_build_random_sample_spec};
use remove_baseline::render_remove_baseline_body;
use simulate::{push_simulate_draft, render_simulate_body, validate_and_build_simulate_spec};
use transform_values::{apply_math_patch, build_linear_scale_for_k, parse_math_slug, render_inline_hook_picker, render_transform_values_body};
use transpose::render_transpose_body;

pub use exclude_reason::render_exclude_with_reason_modal;
pub use state::{ConstantKOp, GroupedSubcolRoleMode, MvFilterPredicateRow, TransformModalFrameReport, TransformModalKind, TransformModalsEguiState};

fn trigger_transform_ok(
    app: &UiApp,
    ds: Option<&DataSheet>,
    from_edit: bool,
    kind: TransformModalKind,
    state: &mut TransformModalsEguiState,
    intents: &mut PendingUiIntents,
) {
    if from_edit {
        if commit_edit_transform_draft_if_needed(app, ds, kind, state, intents) {
            intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
        }
    } else if let Some(sheet) = ds {
        match build_standalone_transform_params(app, sheet, kind, state) {
            Ok(cmd_params) => {
                state.pending_standalone_transform_params = Some(cmd_params);
                intents.push(UiIntent::DialogButtonAction { action: String::from("__transform_standalone_commit") });
            }
            Err(err) => {
                state.validation_error = Some(err);
            }
        }
    } else {
        intents.push(UiIntent::CloseTransformModal);
    }
}

/// Return `true` when `ActiveDialog::EditAnalysisParameters` edits a `Transform` analysis spec.
#[must_use]
pub fn is_transform_edit_dialog_active(app: &UiApp) -> bool {
    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return false;
    };
    if let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() {
        return matches!(spec.kind, AnalysisKind::Transform(_));
    }
    app.document().result_sheet(result_sheet_id).is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::Transform(_)))
}

/// Render reactive Transform / Remove Baseline / MV Filter / Extract modals.
pub fn render_transform_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut TransformModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> TransformModalFrameReport {
    let from_edit = is_transform_edit_dialog_active(app);
    if !from_edit {
        state.synced_edit_sheet_id = None;
    } else {
        state.synced_standalone_key = None;
    }
    if !from_edit && state.open_kind.is_none() {
        state.synced_standalone_key = None;
        state.hook_picker_open = false;
        state.validation_error = None;
        return TransformModalFrameReport::default();
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if state.hook_picker_open {
            state.hook_picker_open = false;
        } else if from_edit {
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        } else {
            intents.push(UiIntent::CloseTransformModal);
        }
    }
    if from_edit {
        sync_transform_edit_state(app, state);
    } else if let Some(kind) = state.open_kind {
        sync_standalone_transform_state(kind, state);
    }

    let draft_kind = if from_edit { app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind) } else { None };
    let base_kind = resolve_effective_modal_kind(draft_kind, state.open_kind);
    let effective_kind = if from_edit && base_kind == TransformModalKind::MvFilterAndTransform && state.edit_extract_sticky {
        TransformModalKind::ExtractAndRearrange
    } else {
        base_kind
    };
    let title = modal_title_for(effective_kind, tokens.locale);

    let vp = ctx.content_rect();
    let dlg_w = (vp.width() - 24.0).clamp_or_lo(320.0, 620.0);
    let dlg_h = (vp.height() - 24.0).clamp_or_lo(240.0, 500.0);

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let source_sheet = resolve_source_sheet(app, state, from_edit);
    let modal_resp = egui::Modal::new(egui::Id::unique("egui_shell_transform_modal")).backdrop_color(tokens.scrim).show(ctx, |ui| {
        super::ui_kit::apply_platform_scroll_style(ui, tokens);
        let inner_w = (dlg_w - 24.0).max(280.0);
        ui.set_width(inner_w);
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.set_max_height(dlg_h);

        ui.heading(RichText::new(title).color(tokens.text_primary));
        ui.add_space(4.0);
        widgets::divider(ui);

        let mut modal_cx = TransformModalCtx { app, ds: source_sheet, state, from_edit, tokens, meta, intents };
        let body_h = (dlg_h - 92.0).max(110.0);
        egui::ScrollArea::vertical().id_salt("transform_modal_scroll").max_width(inner_w).max_height(body_h).auto_shrink([false, false]).show(
            ui,
            |body| {
                body.set_max_width((inner_w - 18.0).max(200.0));
                match effective_kind {
                    TransformModalKind::TransformValues => render_transform_values_body(body, &mut modal_cx),
                    TransformModalKind::Normalize => render_normalize_body(body, &mut modal_cx),
                    TransformModalKind::RemoveBaseline => render_remove_baseline_body(body, &mut modal_cx),
                    TransformModalKind::MvFilterAndTransform => render_mv_filter_transform_body(body, &mut modal_cx),
                    TransformModalKind::Transpose => render_transpose_body(body, &mut modal_cx),
                    TransformModalKind::PruneRows => render_prune_rows_body(body, &mut modal_cx),
                    TransformModalKind::ExtractAndRearrange => render_extract_and_rearrange_body(body, &mut modal_cx),
                    TransformModalKind::Simulate => render_simulate_body(body, &mut modal_cx),
                    TransformModalKind::RandomSample => render_random_sample_body(body, &mut modal_cx),
                }

                if modal_cx.state.hook_picker_open {
                    body.add_space(6.0);
                    render_inline_hook_picker(body, modal_cx.app, modal_cx.state, modal_cx.tokens, modal_cx.meta);
                }

                if let Some(err) = &modal_cx.state.validation_error {
                    body.add_space(4.0);
                    body.add(
                        egui::Label::new(RichText::new(err).color(modal_cx.tokens.link_red).size(modal_cx.tokens.metrics.font_ui_small_pt))
                            .wrap()
                            .selectable(true),
                    );
                }
            },
        );

        ui.add_space(6.0);
        widgets::divider(ui);
        ui.add_space(4.0);
        render_transform_footer(ui, &mut modal_cx, effective_kind);
    });

    if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && !state.hook_picker_open
        && state.validation_error.is_none()
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
    {
        trigger_transform_ok(app, source_sheet, from_edit, effective_kind, state, intents);
    }

    let title_for_ak = title.to_owned();
    modal_resp.response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Dialog, true, title_for_ak.clone()));

    let capture = finalize_egui_modal_response(
        ctx,
        &modal_resp,
        ModalCaptureSpec { widget_id: "dialog.transform", title, z_dialog: ZLayer::ModalDialog },
        meta,
    );
    TransformModalFrameReport {
        modal_open: true,
        dialog_rect_pt: capture.dialog_rect_pt,
        outside_click_captured: capture.outside_click_captured,
        outside_wheel_captured: capture.outside_wheel_captured,
    }
}

fn resolve_effective_modal_kind(draft_kind: Option<&AnalysisKind>, open_kind: Option<TransformModalKind>) -> TransformModalKind {
    if let Some(AnalysisKind::Transform(spec)) = draft_kind {
        return match spec {
            TransformAnalysisSpec::Math { .. } => TransformModalKind::TransformValues,
            TransformAnalysisSpec::Normalize { .. } => TransformModalKind::Normalize,
            TransformAnalysisSpec::RemoveBaseline { .. } => TransformModalKind::RemoveBaseline,
            TransformAnalysisSpec::SelectAndTransform { roles, .. } => {
                if roles.as_ref().is_some_and(|r| !r.is_empty()) {
                    TransformModalKind::ExtractAndRearrange
                } else {
                    TransformModalKind::MvFilterAndTransform
                }
            }
            TransformAnalysisSpec::Transpose { .. } => TransformModalKind::Transpose,
            TransformAnalysisSpec::PruneRows { .. } => TransformModalKind::PruneRows,
            TransformAnalysisSpec::Simulate { .. } => TransformModalKind::Simulate,
            TransformAnalysisSpec::RandomSample { .. } => TransformModalKind::RandomSample,
        };
    }
    open_kind.unwrap_or(TransformModalKind::TransformValues)
}

fn modal_title_for(kind: TransformModalKind, locale: &str) -> &'static str {
    let norm = normalize_locale(locale);
    match kind {
        TransformModalKind::TransformValues => tr(norm, "transform.title.values"),
        TransformModalKind::Normalize => tr(norm, "transform.title.normalize"),
        TransformModalKind::RemoveBaseline => tr(norm, "analysis.remove_baseline"),
        TransformModalKind::MvFilterAndTransform => tr(norm, "transform.title.mv_filter"),
        TransformModalKind::ExtractAndRearrange => tr(norm, "transform.title.extract"),
        TransformModalKind::Transpose => tr(norm, "transform.title.transpose"),
        TransformModalKind::PruneRows => tr(norm, "transform.title.prune"),
        TransformModalKind::Simulate => tr(norm, "transform.title.simulate"),
        TransformModalKind::RandomSample => tr(norm, "transform.title.random_sample"),
    }
}

fn resolve_source_sheet<'a>(app: &'a UiApp, state: &TransformModalsEguiState, from_edit: bool) -> Option<&'a DataSheet> {
    let doc = app.document();
    if from_edit && let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() {
        return spec
            .source_sheet_id
            .as_ref()
            .and_then(|src| doc.data_sheet(src).or_else(|| doc.result_sheet(src).and_then(|rs| rs.analyzable_data.as_ref())));
    }
    state
        .target_sheet_id
        .as_ref()
        .and_then(|id| doc.data_sheet(id))
        .or_else(|| doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)))
        .or_else(|| doc.data_sheets.first())
}

fn reset_transform_draft_fields(state: &mut TransformModalsEguiState) {
    *state = TransformModalsEguiState {
        open_kind: state.open_kind,
        target_sheet_id: state.target_sheet_id.clone(),
        synced_edit_sheet_id: state.synced_edit_sheet_id.clone(),
        synced_standalone_key: state.synced_standalone_key.clone(),
        exclude_reason_draft: state.exclude_reason_draft.clone(),
        exclude_note_draft: state.exclude_note_draft.clone(),
        synced_exclude_tag: state.synced_exclude_tag.clone(),
        exclude_session_synced: state.exclude_session_synced,
        pending_standalone_transform_params: state.pending_standalone_transform_params.clone(),
        baseline_cols: vec![0],
        ..TransformModalsEguiState::default()
    };
}

fn sync_standalone_transform_state(kind: TransformModalKind, state: &mut TransformModalsEguiState) {
    let key = (kind, state.target_sheet_id.clone());
    if state.synced_standalone_key.as_ref() == Some(&key) {
        return;
    }
    state.synced_standalone_key = Some(key);
    reset_transform_draft_fields(state);
}

fn sync_transform_edit_state(app: &UiApp, state: &mut TransformModalsEguiState) {
    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return;
    };
    if state.synced_edit_sheet_id.as_deref() == Some(result_sheet_id.as_str()) {
        return;
    }
    state.synced_edit_sheet_id = Some(result_sheet_id.as_str().to_owned());
    reset_transform_draft_fields(state);
    let spec = app.canvas_dialogs.edit_params.draft.as_ref().or_else(|| app.document().result_sheet(result_sheet_id).map(|rs| &rs.analysis));
    state.standalone_selected_cols = spec.map(|s| s.selected_data_sets.clone()).unwrap_or_default();
    let synced_pharm = spec.and_then(|s| match &s.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Math { pharmacology_preset, .. }) => *pharmacology_preset,
        _ => None,
    });
    state.pharmacology_mode = synced_pharm.is_some();
    state.standalone_pharmacology_preset = synced_pharm;
    match spec.map(|s| &s.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Math { y_transform, .. })) => {
            if let Some((op, k)) = y_transform.and_then(ConstantKOp::infer_from_preset) {
                state.selected_k_op = Some(op);
                state.constant_k_draft = crate::grid_view::format_localized_draft_f64(k, &app.locale_preset);
            }
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, .. })) => {
            state.baseline_cols = if baseline_columns.is_empty() { vec![0] } else { baseline_columns.clone() };
            state.baseline_op = match operation {
                BaselineOperation::Ratio => 1,
                BaselineOperation::PercentChange => 2,
                BaselineOperation::FractionalChange => 3,
                BaselineOperation::Add => 4,
                BaselineOperation::Multiply => 5,
                BaselineOperation::Difference => 0,
            };
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, per_data_set })) => {
            state.norm_zero_idx = match zero_anchor {
                NormalizeAnchor::FirstRow => 1,
                NormalizeAnchor::FixedValue(_) => 2,
                _ => 0,
            };
            state.norm_hundred_idx = match hundred_anchor {
                NormalizeAnchor::ColumnSum => 1,
                NormalizeAnchor::LastRow => 2,
                _ => 0,
            };
            state.norm_percent = *output_percent;
            state.norm_per_dataset = *per_data_set;
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles })) => {
            state.transpose_swap_titles = *swap_row_and_column_titles;
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { every_k_rows, average_window })) => {
            state.prune_every_k_rows = (*every_k_rows).max(1);
            state.prune_every_k_draft = state.prune_every_k_rows.to_string();
            state.prune_average_window = *average_window;
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula,
            target_archetype,
            derived_columns,
            complete_rows_only,
            row_title_column,
            include_variable_name_prefixes,
            roles,
            ..
        })) => {
            state.filter_formula_draft = filter_formula.clone().unwrap_or_default();
            state.extract_target_kind = Some(*target_archetype);
            state.derived_cols = derived_columns.iter().map(|d| (d.title.clone(), d.formula.clone())).collect();
            state.extract_complete_rows_only = *complete_rows_only;
            state.extract_row_title_column = *row_title_column;
            state.extract_include_prefixes = *include_variable_name_prefixes;
            state.extract_roles = roles.clone().unwrap_or_default();
            state.edit_extract_sticky = roles.as_ref().is_some_and(|r| !r.is_empty());
            state.extract_grouped_subcol_mode = if *target_archetype == TableKind::Grouped {
                if state.extract_roles.subject.is_some() {
                    GroupedSubcolRoleMode::Subject
                } else if state.extract_roles.replicate.is_some() {
                    GroupedSubcolRoleMode::Replicate
                } else {
                    GroupedSubcolRoleMode::None
                }
            } else {
                GroupedSubcolRoleMode::None
            };
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed,
            row_count,
            replicates,
            x_min,
            x_max,
            equation_id,
            parameters,
            noise,
            ..
        })) => {
            state.sim_seed_draft = seed.to_string();
            state.sim_row_count_draft = row_count.to_string();
            state.sim_replicates_draft = replicates.to_string();
            state.sim_x_min_draft = format_draft_f64(*x_min, &app.locale_preset);
            state.sim_x_max_draft = format_draft_f64(*x_max, &app.locale_preset);
            state.sim_equation_id_draft = equation_id.clone();
            let param_sep = if app.locale_preset.decimal_separator == ',' { "; " } else { ", " };
            state.sim_params_draft =
                parameters.iter().map(|(k, v)| format!("{k}={}", format_draft_f64(*v, &app.locale_preset))).collect::<Vec<_>>().join(param_sep);
            let (nkind, nparam) = match noise {
                SimulationNoise::None => (0, String::from("5")),
                SimulationNoise::Gaussian { sd } => (1, format_draft_f64(*sd, &app.locale_preset)),
                SimulationNoise::RelativePercent { cv_percent } => (2, format_draft_f64(*cv_percent, &app.locale_preset)),
                SimulationNoise::Poisson => (3, String::from("5")),
            };
            state.sim_noise_kind = nkind;
            state.sim_noise_param_draft = nparam;
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed, sample_size, stratify_column, proportional_allocation })) => {
            state.rand_seed_draft = seed.to_string();
            state.rand_sample_size_draft = sample_size.to_string();
            state.rand_stratify_col = *stratify_column;
            state.rand_proportional_allocation = *proportional_allocation;
        }
        _ => {}
    }
}

fn render_transform_footer(ui: &mut Ui, cx: &mut TransformModalCtx<'_>, kind: TransformModalKind) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let is_create_mode = !from_edit || app.canvas_dialogs.edit_params.pending_create;
    let enablement = state
        .validation_error
        .as_deref()
        .map_or_else(crate::modal_predicates::ControlEnablement::enabled, crate::modal_predicates::ControlEnablement::disabled);
    let footer_spec = super::ui_kit::AnalysisParamFooterSpec {
        locale: tokens.locale,
        is_create_mode,
        show_save_default: false,
        saved_as_default: false,
        show_method_reference: false,
        method_reference_open: false,
        ok_enablement: enablement.clone(),
        apply_enablement: enablement,
    };
    match super::ui_kit::render_analysis_param_footer(ui, tokens, meta, &footer_spec) {
        super::ui_kit::AnalysisParamFooterAction::None
        | super::ui_kit::AnalysisParamFooterAction::SaveDefault
        | super::ui_kit::AnalysisParamFooterAction::ToggleMethodReference => {}
        super::ui_kit::AnalysisParamFooterAction::Cancel => {
            if from_edit {
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            } else {
                intents.push(UiIntent::CloseTransformModal);
            }
        }
        super::ui_kit::AnalysisParamFooterAction::Apply => {
            if from_edit && commit_edit_transform_draft_if_needed(app, ds, kind, state, intents) {
                intents.push(UiIntent::DialogButtonAction { action: String::from("apply") });
            }
        }
        super::ui_kit::AnalysisParamFooterAction::Commit => {
            trigger_transform_ok(app, ds, from_edit, kind, state, intents);
        }
    }
}

fn commit_edit_transform_draft_if_needed(
    app: &UiApp,
    ds: Option<&DataSheet>,
    kind: TransformModalKind,
    state: &mut TransformModalsEguiState,
    intents: &mut PendingUiIntents,
) -> bool {
    match kind {
        TransformModalKind::TransformValues => {
            let Some(k_op) = state.selected_k_op else {
                return true;
            };
            match build_linear_scale_for_k(k_op, &state.constant_k_draft, &app.locale_preset) {
                Ok(linear) => {
                    let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
                    apply_math_patch(draft_spec.as_mut(), None, Some(Some(linear)), None, intents);
                    true
                }
                Err(err) => {
                    state.validation_error = Some(err);
                    false
                }
            }
        }
        TransformModalKind::Simulate => match validate_and_build_simulate_spec(state, &app.locale_preset) {
            Ok(tr_spec) => {
                push_simulate_draft(app, tr_spec, intents);
                true
            }
            Err(err) => {
                state.validation_error = Some(err);
                false
            }
        },
        TransformModalKind::RandomSample => match validate_and_build_random_sample_spec(ds, state) {
            Ok(tr_spec) => {
                if let Some(mut spec) = app.canvas_dialogs.edit_params.draft.clone() {
                    spec.kind = AnalysisKind::Transform(tr_spec);
                    intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
                }
                true
            }
            Err(err) => {
                state.validation_error = Some(err);
                false
            }
        },
        TransformModalKind::ExtractAndRearrange => {
            let target_kind = state.extract_target_kind.unwrap_or(TableKind::Xy);
            let bound_cols = if let Some(sheet) = ds {
                match resolve_extract_selected_cols(sheet, state, target_kind) {
                    Ok(cols) => cols,
                    Err(err) => {
                        state.validation_error = Some(err);
                        return false;
                    }
                }
            } else {
                None
            };
            if let Some(mut spec) = app.canvas_dialogs.edit_params.draft.clone() {
                if let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                    target_archetype,
                    complete_rows_only,
                    include_variable_name_prefixes,
                    roles,
                    ..
                }) = &mut spec.kind
                {
                    *target_archetype = target_kind;
                    *complete_rows_only = state.extract_complete_rows_only;
                    *include_variable_name_prefixes = state.extract_include_prefixes;
                    *roles = if supports_mv_role_pivot(ds, target_kind) && !state.extract_roles.is_empty() {
                        Some(state.extract_roles.clone())
                    } else {
                        None
                    };
                }
                if let Some(cols) = bound_cols {
                    spec.selected_data_sets = cols;
                }
                intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
            }
            true
        }
        _ => true,
    }
}

fn build_standalone_transform_params(
    app: &UiApp,
    ds: &DataSheet,
    kind: TransformModalKind,
    state: &TransformModalsEguiState,
) -> Result<Value, String> {
    match kind {
        TransformModalKind::TransformValues => {
            let x_transform = state.standalone_x_preset.as_deref().and_then(parse_math_slug);
            let y_transform = match state.standalone_y_preset.as_deref() {
                None | Some("none") => None,
                Some(slug) => {
                    if let Some(k_op) = ConstantKOp::from_slug(slug) {
                        Some(build_linear_scale_for_k(k_op, &state.constant_k_draft, &app.locale_preset)?)
                    } else {
                        parse_math_slug(slug)
                    }
                }
            };
            let mut obj = json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform,
                    y_transform,
                    error_propagation: state.standalone_error_propagation,
                    pharmacology_preset: state.standalone_pharmacology_preset,
                    interchange_xy: false,
                    zero_x_substitute: None,
                    asymmetric_ci_policy: Default::default(),
                }),
            });
            if state.create_new_graph
                && let Some(m) = obj.as_object_mut()
            {
                m.insert(String::from("create_graph"), Value::Bool(true));
            }
            Ok(obj)
        }
        TransformModalKind::Normalize => {
            let mut obj = json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": "normalize",
                "zero_anchor": match state.norm_zero_idx { 1 => json!("first_row"), 2 => json!({ "FixedValue": 0.0 }), _ => json!("smallest") },
                "hundred_anchor": match state.norm_hundred_idx { 1 => "column_sum", 2 => "last_row", _ => "largest" },
                "as_fraction": !state.norm_percent,
                "per_data_set": state.norm_per_dataset,
            });
            if state.create_new_graph
                && let Some(m) = obj.as_object_mut()
            {
                m.insert(String::from("create_graph"), Value::Bool(true));
            }
            Ok(obj)
        }
        TransformModalKind::RemoveBaseline => Ok(json!({
            "source_sheet_id": ds.id.as_str(),
            "kind": "remove_baseline",
            "baseline_columns": if state.baseline_cols.is_empty() { vec![0] } else { state.baseline_cols.clone() },
            "operation": match state.baseline_op {
                1 => "ratio",
                2 => "percent_change",
                3 => "fractional_change",
                _ => "difference",
            },
        })),
        TransformModalKind::MvFilterAndTransform | TransformModalKind::ExtractAndRearrange => {
            let is_extract = kind == TransformModalKind::ExtractAndRearrange;
            let default_target = if is_extract { TableKind::Xy } else { TableKind::MultipleVariables };
            let filter_formula = (!state.filter_formula_draft.trim().is_empty()).then(|| state.filter_formula_draft.trim().to_owned());
            let target_archetype = state.extract_target_kind.unwrap_or(default_target);
            let derived_columns =
                state.derived_cols.iter().map(|(title, formula)| DerivedColumnFormula::new(title.clone(), formula.clone())).collect();
            let bound_cols = if is_extract { resolve_extract_selected_cols(ds, state, target_archetype)? } else { None };
            let selected_cols = bound_cols.unwrap_or_else(|| state.standalone_selected_cols.clone());
            let roles = if is_extract && supports_mv_role_pivot(Some(ds), target_archetype) && !state.extract_roles.is_empty() {
                Some(state.extract_roles.clone())
            } else {
                None
            };
            let kind_val = serde_json::to_value(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                filter_formula,
                target_archetype,
                derived_columns,
                complete_rows_only: is_extract && state.extract_complete_rows_only,
                subject_column: None,
                row_title_column: None,
                contingency_count_column: None,
                include_variable_name_prefixes: is_extract && state.extract_include_prefixes,
                roles,
            }))
            .map_err(|err| format!("Failed to encode select/transform spec: {err}"))?;
            let mut obj = json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": kind_val,
            });
            if !selected_cols.is_empty()
                && let Some(m) = obj.as_object_mut()
            {
                m.insert(String::from("selected_data_sets"), json!(selected_cols));
            }
            Ok(obj)
        }
        TransformModalKind::Transpose => Ok(json!({
            "source_sheet_id": ds.id.as_str(),
            "kind": "transpose",
            "swap_row_and_column_titles": state.transpose_swap_titles,
        })),
        TransformModalKind::PruneRows => Ok(json!({
            "source_sheet_id": ds.id.as_str(),
            "kind": "prune_rows",
            "every_k_rows": state.prune_every_k_rows.max(1),
            "average_window": state.prune_average_window,
        })),
        TransformModalKind::Simulate => {
            let tr_spec = validate_and_build_simulate_spec(state, &app.locale_preset)?;
            let kind_val = serde_json::to_value(AnalysisKind::Transform(tr_spec)).map_err(|err| format!("Failed to encode simulate spec: {err}"))?;
            Ok(json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": kind_val,
            }))
        }
        TransformModalKind::RandomSample => {
            let tr_spec = validate_and_build_random_sample_spec(Some(ds), state)?;
            let kind_val =
                serde_json::to_value(AnalysisKind::Transform(tr_spec)).map_err(|err| format!("Failed to encode random sample spec: {err}"))?;
            Ok(json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": kind_val,
            }))
        }
    }
}
