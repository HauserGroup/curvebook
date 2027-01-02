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

use curvebook_doc::{AnalysisKind, DataSheet, DerivedColumnFormula, MathTransformPreset, SimulationNoise, TableKind, TransformAnalysisSpec};
use curvebook_math::SafeClamp;
use egui::{Context, Key, Modifiers, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::{LocalePreset, normalize_locale, tr};

use super::inspect_bridge::ModalCaptureReport;
use super::ui_kit::{ModalFrameCtx, ModalScrollMode, ModalShellSpec, show_modal_shell};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};

use crate::grid_view::format_localized_draft_f64;
use extract::{render_extract_and_rearrange_body, resolve_extract_selected_cols, supports_mv_role_pivot};
use helpers::{TransformModalCtx, relocalize_numeric_draft};
use mv_filter::render_mv_filter_transform_body;
use normalize::{render_normalize_body, sync_normalize_from_spec, validate_and_build_normalize_spec};
use prune_rows::render_prune_rows_body;
use random_sample::{existing_saved_random_sample_seed, render_random_sample_body, validate_and_build_random_sample_spec};
use remove_baseline::{render_remove_baseline_body, sync_remove_baseline_from_spec, validate_and_build_remove_baseline_spec};
use simulate::{
    existing_saved_simulate_seed, push_simulate_draft, relocalize_simulate_params_draft, render_simulate_body, validate_and_build_simulate_spec,
};
use transform_values::{
    apply_math_extra_patch, apply_math_patch, build_linear_scale_for_k, constant_k_unchanged, interchange_xy_enablement, parse_math_slug,
    parse_zero_x_substitute, render_inline_hook_picker, render_transform_values_body, saved_zero_x_substitute, zero_x_field_shown,
    zero_x_substitute_to_store,
};
use transpose::render_transpose_body;

pub use exclude_reason::render_exclude_with_reason_modal;
pub use state::{BaselineSourceMode, ConstantKOp, GroupedSubcolRoleMode, MvFilterPredicateRow, TransformModalKind, TransformModalsEguiState};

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
) -> ModalCaptureReport {
    let from_edit = is_transform_edit_dialog_active(app);
    if !from_edit {
        state.synced_edit_sheet_id = None;
        state.synced_edit_baseline = None;
        if state.open_kind.is_none() {
            state.synced_edit_decimal_sep = None;
        }
    } else {
        state.synced_standalone_key = None;
    }
    if !from_edit && state.open_kind.is_none() {
        state.synced_standalone_key = None;
        state.values.hook_picker_open = false;
        state.validation_error = None;
        return ModalCaptureReport::default();
    }
    if from_edit {
        sync_transform_edit_state(app, state);
    } else if let Some(kind) = state.open_kind {
        let was_same_key = state.synced_standalone_key.as_ref() == Some(&(kind, state.target_sheet_id.clone()));
        sync_standalone_transform_state(kind, state);
        if was_same_key
            && let Some(old_sep) = state.synced_edit_decimal_sep
            && old_sep != app.locale_preset.decimal_separator
        {
            let old_preset = if old_sep == ',' { LocalePreset::comma_semicolon("de") } else { LocalePreset::period_comma("en") };
            relocalize_transform_numeric_drafts(state, &old_preset, &app.locale_preset);
        }
        state.synced_edit_decimal_sep = Some(app.locale_preset.decimal_separator);
    }

    let draft_kind = if from_edit { app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind) } else { None };
    let base_kind = resolve_effective_modal_kind(draft_kind, state.open_kind);
    let effective_kind = if from_edit && base_kind == TransformModalKind::MvFilterAndTransform && state.extract.edit_sticky {
        TransformModalKind::ExtractAndRearrange
    } else {
        base_kind
    };
    let title = modal_title_for(effective_kind, tokens.locale);

    let vp = ctx.content_rect();
    let dlg_w = (vp.width() - 24.0).clamp_or_lo(320.0, 620.0);
    let dlg_h = (vp.height() - 24.0).clamp_or_lo(240.0, 640.0);

    let enter_guard = super::ui_kit::ModalEnterGuard::capture(ctx);
    let source_sheet = resolve_source_sheet(app, state, from_edit);
    let inner_w = (dlg_w - 24.0).max(280.0);
    let body_h = (dlg_h - 92.0).max(110.0);

    let mut spec = ModalShellSpec::new(egui::Id::unique("egui_shell_transform_modal"), "dialog.transform", title);
    spec.scroll_id_salt = Some(egui::Id::unique("transform_modal_scroll"));
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, dlg_h);
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: 18.0, always_visible: false };
    spec.scroll_max_height = Some(body_h);
    spec.fill_scroll_height = false;

    let mut shared = (state, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |ui, _, _| {
            widgets::divider(ui);
        },
        |body, _w, _h, meta, (state, intents)| {
            let mut form = super::form_ctx::FormCtx::modal(body, tokens, meta);
            if state.show_method_reference {
                let summary = transform_method_reference_summary(effective_kind);
                super::stats_modals::render_method_reference_panel(
                    form.ui,
                    tokens,
                    form.meta,
                    tokens.locale,
                    summary,
                    None,
                    &mut state.show_method_reference,
                );
                form.ui.add_space(tokens.metrics.space_md);
            }
            let mut modal_cx = TransformModalCtx { app, ds: source_sheet, state, from_edit, intents };
            match effective_kind {
                TransformModalKind::TransformValues => render_transform_values_body(&mut form, &mut modal_cx),
                TransformModalKind::Normalize => render_normalize_body(&mut form, &mut modal_cx),
                TransformModalKind::RemoveBaseline => render_remove_baseline_body(&mut form, &mut modal_cx),
                TransformModalKind::MvFilterAndTransform => render_mv_filter_transform_body(&mut form, &mut modal_cx),
                TransformModalKind::Transpose => render_transpose_body(&mut form, &mut modal_cx),
                TransformModalKind::PruneRows => render_prune_rows_body(&mut form, &mut modal_cx),
                TransformModalKind::ExtractAndRearrange => render_extract_and_rearrange_body(&mut form, &mut modal_cx),
                TransformModalKind::Simulate => render_simulate_body(&mut form, &mut modal_cx),
                TransformModalKind::RandomSample => render_random_sample_body(&mut form, &mut modal_cx),
            }

            if effective_kind != TransformModalKind::TransformValues && modal_cx.state.values.hook_picker_open {
                form.ui.add_space(tokens.metrics.space_md);
                render_inline_hook_picker(form.ui, &mut modal_cx, form.tokens, form.meta);
            }
        },
        |ui, meta, (state, intents)| {
            if let Some(err) = state.validation_error.clone() {
                ui.add_space(tokens.metrics.space_xs);
                let mut err_form = super::form_ctx::FormCtx::modal(ui, tokens, meta);
                err_form.inline_field_error("edit.transform.validation_error", &err);
            }
            ui.add_space(tokens.metrics.space_xs);
            widgets::divider(ui);
            ui.add_space(tokens.metrics.space_xs);
            let mut form = super::form_ctx::FormCtx::modal(ui, tokens, meta);
            let mut modal_cx = TransformModalCtx { app, ds: source_sheet, state, from_edit, intents };
            render_transform_footer(&mut form, &mut modal_cx, effective_kind);
        },
    );

    let (state, intents) = shared;
    let standalone_clean_dismiss = if !from_edit {
        let key = egui::Id::unique("cb_standalone_transform_backdrop_fp_v1");
        let cur_fp = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            effective_kind.hash(&mut hasher);
            format!("{:?}", state).hash(&mut hasher);
            hasher.finish()
        };
        let initial_fp = ctx.data_mut(|d| {
            let entry = d.get_temp_mut_or_insert_with(key, || (effective_kind, cur_fp));
            if entry.0 != effective_kind {
                *entry = (effective_kind, cur_fp);
            }
            entry.1
        });
        if out.backdrop_clicked && cur_fp == initial_fp && !egui::Popup::is_any_open(ctx) {
            ctx.data_mut(|d| d.remove::<(TransformModalKind, u64)>(key));
            intents.push(UiIntent::CloseTransformModal);
            true
        } else {
            false
        }
    } else {
        super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents)
    };
    if !standalone_clean_dismiss && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        if state.values.hook_picker_open {
            state.values.hook_picker_open = false;
        } else if state.show_method_reference {
            state.show_method_reference = false;
        } else {
            let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
            if from_edit {
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            } else {
                intents.push(UiIntent::CloseTransformModal);
            }
        }
    } else if enter_guard.consume_submit_enter(ctx, !state.values.hook_picker_open && state.validation_error.is_none()) {
        trigger_transform_ok(app, source_sheet, from_edit, effective_kind, state, intents);
    }

    out.capture
}

fn is_extract_rearrange_spec(spec: &TransformAnalysisSpec) -> bool {
    let TransformAnalysisSpec::SelectAndTransform {
        filter_formula, derived_columns, complete_rows_only, include_variable_name_prefixes, roles, ..
    } = spec
    else {
        return false;
    };
    roles.as_ref().is_some_and(|r| !r.is_empty())
        || (filter_formula.as_deref().is_none_or(|f| f.trim().is_empty())
            && derived_columns.is_empty()
            && (*complete_rows_only || *include_variable_name_prefixes))
}

fn resolve_effective_modal_kind(draft_kind: Option<&AnalysisKind>, open_kind: Option<TransformModalKind>) -> TransformModalKind {
    if let Some(AnalysisKind::Transform(spec)) = draft_kind {
        return match spec {
            TransformAnalysisSpec::Math { .. } => TransformModalKind::TransformValues,
            TransformAnalysisSpec::Normalize { .. } => TransformModalKind::Normalize,
            TransformAnalysisSpec::RemoveBaseline { .. } => TransformModalKind::RemoveBaseline,
            TransformAnalysisSpec::SelectAndTransform { .. } => {
                if is_extract_rearrange_spec(spec) {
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
        return spec.source_sheet_id.as_ref().and_then(|src| super::stats_modals::resolve_source_data_sheet(doc, src));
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
        synced_edit_session_seq: state.synced_edit_session_seq,
        synced_edit_decimal_sep: state.synced_edit_decimal_sep,
        synced_standalone_key: state.synced_standalone_key.clone(),
        pending_standalone_transform_params: state.pending_standalone_transform_params.clone(),
        exclude: state.exclude.clone(),
        baseline: state::RemoveBaselineDraft { cols: vec![0], ..Default::default() },
        ..TransformModalsEguiState::default()
    };
}

fn relocalize_transform_numeric_drafts(state: &mut TransformModalsEguiState, old_preset: &LocalePreset, new_preset: &LocalePreset) {
    relocalize_numeric_draft(&mut state.values.zero_x_substitute_draft, old_preset, new_preset);
    relocalize_numeric_draft(&mut state.values.constant_k_draft, old_preset, new_preset);
    relocalize_numeric_draft(&mut state.normalize.zero_custom_draft, old_preset, new_preset);
    relocalize_numeric_draft(&mut state.normalize.hundred_custom_draft, old_preset, new_preset);
    relocalize_numeric_draft(&mut state.baseline.constant_draft, old_preset, new_preset);
    relocalize_numeric_draft(&mut state.simulate.x_min_draft, old_preset, new_preset);
    relocalize_numeric_draft(&mut state.simulate.x_max_draft, old_preset, new_preset);
    relocalize_numeric_draft(&mut state.simulate.noise_param_draft, old_preset, new_preset);
    relocalize_simulate_params_draft(&mut state.simulate.params_draft, old_preset, new_preset);
}

fn sync_standalone_transform_state(kind: TransformModalKind, state: &mut TransformModalsEguiState) {
    let key = (kind, state.target_sheet_id.clone());
    if state.synced_standalone_key.as_ref() == Some(&key) {
        return;
    }
    state.synced_standalone_key = Some(key);
    reset_transform_draft_fields(state);
    if kind == TransformModalKind::TransformValues {
        state.values.standalone_y_preset = Some(String::from("log10"));
    } else if kind == TransformModalKind::RandomSample {
        state.random_sample.seed_draft = crate::fresh_seed::fresh_random_seed().map_or_else(|_| String::new(), |seed| seed.to_string());
    }
}

/// Construct the initial standalone transform modal state as opened by a user (exposed for parity tests).
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn open_standalone_transform_state_for_test(kind: TransformModalKind, target_sheet_id: curvebook_doc::SheetId) -> TransformModalsEguiState {
    let mut state = TransformModalsEguiState { open_kind: Some(kind), target_sheet_id: Some(target_sheet_id), ..Default::default() };
    sync_standalone_transform_state(kind, &mut state);
    state
}

fn sync_localized_transform_numeric_drafts(spec: Option<&curvebook_doc::AnalysisSpec>, preset: &LocalePreset, state: &mut TransformModalsEguiState) {
    match spec.map(|s| &s.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Math { y_transform, zero_x_substitute, .. })) => {
            state.values.zero_x_substitute_draft = zero_x_substitute.map(|v| format_localized_draft_f64(v, preset)).unwrap_or_default();
            if let Some((op, k)) = y_transform.and_then(ConstantKOp::infer_from_preset) {
                state.values.selected_k_op = Some(op);
                state.values.constant_k_draft = format_localized_draft_f64(k, preset);
            }
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns,
            operation,
            baseline_kind,
            retain_unselected_columns,
        })) => {
            sync_remove_baseline_from_spec(
                baseline_columns,
                *operation,
                baseline_kind.as_ref(),
                *retain_unselected_columns,
                preset,
                &mut state.baseline,
            );
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, per_data_set })) => {
            sync_normalize_from_spec(zero_anchor, hundred_anchor, *output_percent, *per_data_set, preset, &mut state.normalize);
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Simulate { x_min, x_max, parameters, noise, .. })) => {
            state.simulate.x_min_draft = format_localized_draft_f64(*x_min, preset);
            state.simulate.x_max_draft = format_localized_draft_f64(*x_max, preset);
            let param_sep = if preset.decimal_separator == ',' { "; " } else { ", " };
            state.simulate.params_draft =
                parameters.iter().map(|(k, v)| format!("{k}={}", format_localized_draft_f64(*v, preset))).collect::<Vec<_>>().join(param_sep);
            if let SimulationNoise::Gaussian { sd } = noise {
                state.simulate.noise_param_draft = format_localized_draft_f64(*sd, preset);
            } else if let SimulationNoise::RelativePercent { cv_percent } = noise {
                state.simulate.noise_param_draft = format_localized_draft_f64(*cv_percent, preset);
            }
        }
        _ => {}
    }
}

fn sync_transform_edit_state(app: &UiApp, state: &mut TransformModalsEguiState) {
    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return;
    };
    let session_seq = app.canvas_dialogs.edit_params.open_session_seq;
    let cur_sep = app.locale_preset.decimal_separator;
    let same_session = state.synced_edit_sheet_id.as_deref() == Some(result_sheet_id.as_str()) && state.synced_edit_session_seq == session_seq;
    if same_session && state.synced_edit_decimal_sep == Some(cur_sep) {
        return;
    }
    if same_session {
        if let Some(old_sep) = state.synced_edit_decimal_sep {
            let old_preset = if old_sep == ',' { LocalePreset::comma_semicolon("de") } else { LocalePreset::period_comma("en") };
            relocalize_transform_numeric_drafts(state, &old_preset, &app.locale_preset);
            if let Some(baseline) = state.synced_edit_baseline.as_mut() {
                baseline.relocalize(&old_preset, &app.locale_preset);
            }
        }
        state.synced_edit_decimal_sep = Some(cur_sep);
        return;
    }
    let spec = app.canvas_dialogs.edit_params.draft.as_ref().or_else(|| app.document().result_sheet(result_sheet_id).map(|rs| &rs.analysis));
    let hydrated_kind = resolve_effective_modal_kind(spec.map(|s| &s.kind), state.open_kind);
    state.synced_edit_sheet_id = Some(result_sheet_id.as_str().to_owned());
    state.synced_edit_session_seq = session_seq;
    state.synced_edit_decimal_sep = Some(cur_sep);
    reset_transform_draft_fields(state);
    state.standalone_selected_cols = spec.map(|s| s.selected_data_sets.clone()).unwrap_or_default();
    let synced_pharm = spec.and_then(|s| match &s.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Math { pharmacology_preset, .. }) => *pharmacology_preset,
        _ => None,
    });
    state.values.pharmacology_mode = synced_pharm.is_some();
    state.values.standalone_pharmacology_preset = synced_pharm;
    match spec.map(|s| &s.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, interchange_xy, .. })) => {
            if let Some(
                MathTransformPreset::ConcentrationToLogM { molar_unit_factor }
                | MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor },
            ) = x_transform
            {
                state.values.conc_unit_factor = *molar_unit_factor;
            }
            state.values.interchange_xy = *interchange_xy;
            sync_localized_transform_numeric_drafts(spec, &app.locale_preset, state);
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { .. } | TransformAnalysisSpec::Normalize { .. })) => {
            sync_localized_transform_numeric_drafts(spec, &app.locale_preset, state);
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles })) => {
            state.transpose_prune.transpose_swap_titles = *swap_row_and_column_titles;
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { every_k_rows, average_window })) => {
            state.transpose_prune.prune_every_k_rows = (*every_k_rows).max(1);
            state.transpose_prune.prune_every_k_draft = state.transpose_prune.prune_every_k_rows.to_string();
            state.transpose_prune.prune_average_window = *average_window;
        }
        Some(AnalysisKind::Transform(
            tr_spec @ TransformAnalysisSpec::SelectAndTransform {
                filter_formula,
                target_archetype,
                derived_columns,
                complete_rows_only,
                row_title_column,
                include_variable_name_prefixes,
                roles,
                ..
            },
        )) => {
            state.mv_filter.filter_formula_draft = filter_formula.clone().unwrap_or_default();
            state.extract.target_kind = Some(*target_archetype);
            state.mv_filter.derived_cols = derived_columns.iter().map(|d| (d.title.clone(), d.formula.clone())).collect();
            state.extract.complete_rows_only = *complete_rows_only;
            state.extract.row_title_column = *row_title_column;
            state.extract.include_prefixes = *include_variable_name_prefixes;
            state.extract.roles = roles.clone().unwrap_or_default();
            state.extract.edit_sticky = is_extract_rearrange_spec(tr_spec);
            state.extract.grouped_subcol_mode = if *target_archetype == TableKind::Grouped {
                if state.extract.roles.subject.is_some() {
                    GroupedSubcolRoleMode::Subject
                } else if state.extract.roles.replicate.is_some() {
                    GroupedSubcolRoleMode::Replicate
                } else {
                    GroupedSubcolRoleMode::None
                }
            } else {
                GroupedSubcolRoleMode::None
            };
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed, row_count, replicates, equation_id, noise, simulation_mode, ..
        })) => {
            state.simulate.seed_draft = seed.to_string();
            state.simulate.row_count_draft = row_count.to_string();
            state.simulate.replicates_draft = replicates.to_string();
            state.simulate.equation_id_draft = equation_id.clone();
            state.simulate.noise_kind = match noise {
                SimulationNoise::None => 0,
                SimulationNoise::Gaussian { .. } => 1,
                SimulationNoise::RelativePercent { .. } => 2,
                SimulationNoise::Poisson => 3,
            };
            state.simulate.noise_param_draft = String::from("5");
            state.simulate.simulation_mode = simulation_mode.clone();
            sync_localized_transform_numeric_drafts(spec, &app.locale_preset, state);
        }
        Some(AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed, sample_size, stratify_column, proportional_allocation })) => {
            state.random_sample.seed_draft = seed.to_string();
            state.random_sample.sample_size_draft = sample_size.to_string();
            state.random_sample.stratify_col = *stratify_column;
            state.random_sample.proportional_allocation = *proportional_allocation;
        }
        _ => {}
    }
    state.synced_edit_baseline = state::SyncedTransformEditBaseline::for_kind(hydrated_kind, state);
}

fn transform_method_reference_summary(kind: TransformModalKind) -> &'static str {
    match kind {
        TransformModalKind::TransformValues => {
            "Applies deterministic algebraic, logarithmic, molar-concentration, or enzyme-kinetics transforms to X and/or Y values, propagating replicate error bars via exact endpoints or first-order delta-method standard errors."
        }
        TransformModalKind::Normalize => {
            "Rescales each series linearly so the chosen 0% and 100% anchors map to 0–100% (or 0–1 fraction), preserving relative spacing within each dataset or across the table."
        }
        TransformModalKind::RemoveBaseline => {
            "Computes baselines from selected columns (row-wise or grand mean), a row range, a fixed constant, a linear trend (centroid or OLS vs X), or paired every-other columns, and transforms each value via difference, ratio, percent/fractional change, add, or multiply."
        }
        TransformModalKind::MvFilterAndTransform => {
            "Evaluates derived-variable formulas and conjunctive row-filter predicates across multiple-variable tables before projecting selected columns into a target table layout."
        }
        TransformModalKind::ExtractAndRearrange => {
            "Reshapes and pivots columns or multiple-variable role bindings (X, Response, Group, Row/Column factors, Replicate/Subject) into a clean downstream analysis table."
        }
        TransformModalKind::Transpose => {
            "Swaps rows and columns of the source data table, optionally exchanging row and column titles to preserve metadata alignment."
        }
        TransformModalKind::PruneRows => "Downsamples dense recordings by retaining every K-th row or averaging non-overlapping K-row windows.",
        TransformModalKind::Simulate => {
            "Generates reproducible synthetic XY curves from built-in parametric models or custom expressions using a seeded PRNG with optional Gaussian, relative %CV, or Poisson noise."
        }
        TransformModalKind::RandomSample => {
            "Draws a without-replacement random or stratified row sample using an unpredictable seed by default, reproducible from the recorded RNG seed."
        }
    }
}

fn render_transform_footer(form: &mut super::form_ctx::FormCtx<'_>, cx: &mut TransformModalCtx<'_>, kind: TransformModalKind) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    let is_create_mode = !from_edit || app.canvas_dialogs.edit_params.pending_create;
    let enablement = state
        .validation_error
        .as_deref()
        .map_or_else(crate::modal_predicates::ControlEnablement::enabled, crate::modal_predicates::ControlEnablement::disabled);
    let footer_spec = super::ui_kit::AnalysisParamFooterSpec {
        locale: tokens.locale,
        is_create_mode,
        show_method_reference: true,
        method_reference_open: state.show_method_reference,
        ok_enablement: enablement.clone(),
        apply_enablement: enablement,
    };
    match super::ui_kit::render_analysis_param_footer(form.ui, tokens, form.meta, &footer_spec) {
        super::ui_kit::AnalysisParamFooterAction::None => {}
        super::ui_kit::AnalysisParamFooterAction::ToggleMethodReference => {
            state.show_method_reference = !state.show_method_reference;
        }
        super::ui_kit::AnalysisParamFooterAction::Cancel => {
            let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(form.ui.ctx());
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
    // Untouched edit dialogs must never rewrite or canonicalize the saved spec (`Pitfall #36`).
    if state.synced_edit_baseline.as_ref().is_some_and(|baseline| baseline.matches_state(kind, state)) {
        return state.validation_error.is_none();
    }
    let committed = match kind {
        TransformModalKind::TransformValues => {
            let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
            let (cur_x, cur_y, cur_pharm) = match draft_spec.as_ref().map(|d| &d.kind) {
                Some(AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, pharmacology_preset, .. })) => {
                    (*x_transform, *y_transform, *pharmacology_preset)
                }
                _ => (None, None, None),
            };
            let saved_zero = saved_zero_x_substitute(draft_spec.as_ref());
            let zero_sub = if zero_x_field_shown(cur_x, cur_pharm, saved_zero) {
                match zero_x_substitute_to_store(&state.values.zero_x_substitute_draft, saved_zero, &app.locale_preset) {
                    Ok(v) => v,
                    Err(err) => {
                        state.validation_error = Some(err);
                        return false;
                    }
                }
            } else {
                None
            };
            let selected_cols = draft_spec.as_ref().map(|d| d.selected_data_sets.clone()).unwrap_or_default();
            let allow_interchange = interchange_xy_enablement(ds, &selected_cols).enabled;
            let next_interchange = allow_interchange && state.values.interchange_xy;
            // Do not re-apply a stale Constant-K Y transform when a pharmacology kinetics preset is active (`CB-1915`).
            if cur_pharm.is_some() {
                state.values.selected_k_op = None;
                apply_math_extra_patch(draft_spec.as_mut(), Some(zero_sub), Some(next_interchange), intents);
                true
            } else {
                if let Some(k_op) = state.values.selected_k_op
                    && !constant_k_unchanged(cur_y, k_op, &state.values.constant_k_draft, &app.locale_preset)
                {
                    match build_linear_scale_for_k(k_op, &state.values.constant_k_draft, &app.locale_preset) {
                        Ok(linear) => {
                            apply_math_patch(draft_spec.as_mut(), None, Some(Some(linear)), None, intents);
                        }
                        Err(err) => {
                            state.validation_error = Some(err);
                            return false;
                        }
                    }
                }
                apply_math_extra_patch(draft_spec.as_mut(), Some(zero_sub), Some(next_interchange), intents);
                true
            }
        }
        TransformModalKind::Normalize => {
            let existing = if let Some(AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. })) =
                app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
            {
                (Some(zero_anchor), Some(hundred_anchor))
            } else {
                (None, None)
            };
            match validate_and_build_normalize_spec(ds, state, existing, &app.locale_preset) {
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
            }
        }
        TransformModalKind::RemoveBaseline => match validate_and_build_remove_baseline_spec(ds, state, &app.locale_preset) {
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
        TransformModalKind::Simulate => match validate_and_build_simulate_spec(state, &app.locale_preset, existing_saved_simulate_seed(app)) {
            Ok(tr_spec) => {
                push_simulate_draft(app, tr_spec, intents);
                true
            }
            Err(err) => {
                state.validation_error = Some(err);
                false
            }
        },
        TransformModalKind::RandomSample => match validate_and_build_random_sample_spec(ds, state, existing_saved_random_sample_seed(app)) {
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
            let target_kind = state.extract.target_kind.unwrap_or(TableKind::Xy);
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
                    row_title_column,
                    include_variable_name_prefixes,
                    roles,
                    ..
                }) = &mut spec.kind
                {
                    *target_archetype = target_kind;
                    *complete_rows_only = state.extract.complete_rows_only;
                    *row_title_column = state.extract.row_title_column;
                    *include_variable_name_prefixes = state.extract.include_prefixes;
                    *roles = if supports_mv_role_pivot(ds, target_kind) && !state.extract.roles.is_empty() {
                        Some(state.extract.roles.clone())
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
    };
    if committed && state.synced_edit_baseline.is_some() {
        state.synced_edit_baseline = state::SyncedTransformEditBaseline::for_kind(kind, state);
    }
    committed
}

/// Build standalone `transform.run` JSON parameters from `state` for `kind` (exposed for parity tests).
#[cfg(any(test, feature = "test-support"))]
pub fn build_standalone_transform_params_for_test(
    app: &UiApp,
    ds: &DataSheet,
    kind: TransformModalKind,
    state: &TransformModalsEguiState,
) -> Result<Value, String> {
    build_standalone_transform_params(app, ds, kind, state)
}

fn build_standalone_transform_params(
    app: &UiApp,
    ds: &DataSheet,
    kind: TransformModalKind,
    state: &TransformModalsEguiState,
) -> Result<Value, String> {
    match kind {
        TransformModalKind::TransformValues => {
            let x_transform = state.values.standalone_x_preset.as_deref().and_then(parse_math_slug);
            let y_transform = match state.values.standalone_y_preset.as_deref() {
                None | Some("none") => None,
                Some(slug) => {
                    if let Some(k_op) = ConstantKOp::from_slug(slug) {
                        Some(build_linear_scale_for_k(k_op, &state.values.constant_k_draft, &app.locale_preset)?)
                    } else {
                        parse_math_slug(slug)
                    }
                }
            };
            let zero_x_substitute = if zero_x_field_shown(x_transform, state.values.standalone_pharmacology_preset, None) {
                parse_zero_x_substitute(&state.values.zero_x_substitute_draft, &app.locale_preset)?
            } else {
                None
            };
            let allow_interchange = interchange_xy_enablement(Some(ds), &state.standalone_selected_cols).enabled;
            let interchange_xy = allow_interchange && state.values.interchange_xy;
            let mut obj = json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform,
                    y_transform,
                    error_propagation: state.values.standalone_error_propagation,
                    pharmacology_preset: state.values.standalone_pharmacology_preset,
                    interchange_xy,
                    zero_x_substitute,
                    asymmetric_ci_policy: Default::default(),
                }),
            });
            if !state.standalone_selected_cols.is_empty()
                && let Some(m) = obj.as_object_mut()
            {
                m.insert(String::from("selected_data_sets"), json!(state.standalone_selected_cols));
            }
            if state.create_new_graph
                && let Some(m) = obj.as_object_mut()
            {
                m.insert(String::from("create_graph"), Value::Bool(true));
            }
            Ok(obj)
        }
        TransformModalKind::Normalize => {
            let tr_spec = validate_and_build_normalize_spec(Some(ds), state, (None, None), &app.locale_preset)?;
            let kind_val = serde_json::to_value(AnalysisKind::Transform(tr_spec)).map_err(|err| format!("Failed to encode normalize spec: {err}"))?;
            let mut obj = json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": kind_val,
            });
            if state.create_new_graph
                && let Some(m) = obj.as_object_mut()
            {
                m.insert(String::from("create_graph"), Value::Bool(true));
            }
            Ok(obj)
        }
        TransformModalKind::RemoveBaseline => {
            let tr_spec = validate_and_build_remove_baseline_spec(Some(ds), state, &app.locale_preset)?;
            let TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, baseline_kind, retain_unselected_columns } = tr_spec else {
                return Err(String::from("Unexpected transform spec variant for RemoveBaseline."));
            };
            let mut obj = json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": "remove_baseline",
                "operation": serde_json::to_value(operation).map_err(|err| format!("Failed to encode baseline operation: {err}"))?,
                "retain_unselected_columns": retain_unselected_columns,
            });
            if let Some(m) = obj.as_object_mut() {
                if let Some(bk) = baseline_kind {
                    m.insert(
                        String::from("baseline_kind"),
                        serde_json::to_value(bk).map_err(|err| format!("Failed to encode baseline kind: {err}"))?,
                    );
                } else {
                    m.insert(String::from("baseline_columns"), json!(baseline_columns));
                }
            }
            Ok(obj)
        }
        TransformModalKind::MvFilterAndTransform | TransformModalKind::ExtractAndRearrange => {
            let is_extract = kind == TransformModalKind::ExtractAndRearrange;
            let default_target = if is_extract { TableKind::Xy } else { TableKind::MultipleVariables };
            let filter_formula =
                (!state.mv_filter.filter_formula_draft.trim().is_empty()).then(|| state.mv_filter.filter_formula_draft.trim().to_owned());
            let target_archetype = state.extract.target_kind.unwrap_or(default_target);
            let derived_columns =
                state.mv_filter.derived_cols.iter().map(|(title, formula)| DerivedColumnFormula::new(title.clone(), formula.clone())).collect();
            let bound_cols = if is_extract { resolve_extract_selected_cols(ds, state, target_archetype)? } else { None };
            let selected_cols = bound_cols.unwrap_or_else(|| state.standalone_selected_cols.clone());
            let roles = if is_extract && supports_mv_role_pivot(Some(ds), target_archetype) && !state.extract.roles.is_empty() {
                Some(state.extract.roles.clone())
            } else {
                None
            };
            let kind_val = serde_json::to_value(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                filter_formula,
                target_archetype,
                derived_columns,
                complete_rows_only: is_extract && state.extract.complete_rows_only,
                subject_column: None,
                row_title_column: if is_extract { state.extract.row_title_column } else { None },
                contingency_count_column: None,
                include_variable_name_prefixes: is_extract && state.extract.include_prefixes,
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
            "swap_row_and_column_titles": state.transpose_prune.transpose_swap_titles,
        })),
        TransformModalKind::PruneRows => Ok(json!({
            "source_sheet_id": ds.id.as_str(),
            "kind": "prune_rows",
            "every_k_rows": state.transpose_prune.prune_every_k_rows.max(1),
            "average_window": state.transpose_prune.prune_average_window,
        })),
        TransformModalKind::Simulate => {
            let tr_spec = validate_and_build_simulate_spec(state, &app.locale_preset, None)?;
            let kind_val = serde_json::to_value(AnalysisKind::Transform(tr_spec)).map_err(|err| format!("Failed to encode simulate spec: {err}"))?;
            Ok(json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": kind_val,
            }))
        }
        TransformModalKind::RandomSample => {
            let tr_spec = validate_and_build_random_sample_spec(Some(ds), state, None)?;
            let kind_val =
                serde_json::to_value(AnalysisKind::Transform(tr_spec)).map_err(|err| format!("Failed to encode random sample spec: {err}"))?;
            Ok(json!({
                "source_sheet_id": ds.id.as_str(),
                "kind": kind_val,
            }))
        }
    }
}
