//! 7-tab `Nonlinear Curve Fitting` modal (plus MV `[Data]` tab) and 3-branch `Hook Constant`
//! browser in `egui 0.37` (`R15.4`, `gui-layout-spec.md` §8.9).

mod compare;
mod constrain_initial;
mod dsl_editor;
mod helpers;
mod hook_picker;
mod model_data;
mod output;
mod range_weight;
mod user_equations;

use std::collections::BTreeMap;
use std::sync::OnceLock;

use curvebook_doc::{AnalysisKind, NonlinearFitSpec, ProjectDocument, SheetId, TableArchetype};
use curvebook_fit::{EquationCatalogEntry, EquationCategory, list_builtin_equations};
use curvebook_math::SafeClamp;
use egui::{Context, Key, Modifiers, Stroke, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::{LocalePreset, normalize_locale, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::form_ctx::FormCtx;
use super::inspect_bridge::ModalCaptureReport;
use super::stat_anova_modal::{ClippedTextSpec, render_selectable_status_text};
use super::stats_modals::{
    AnalysisModalHost, XScaleWarningBannerSpec, dispatch_analysis_param_footer, render_x_scale_warning_banner, show_analysis_modal,
};
use super::ui_kit::ModalShellSpec;
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

pub(crate) use helpers::collect_sheet_active_x_values;
pub use hook_picker::render_hook_constant_modal;
pub use output::{FitCiChoice, fit_ci_hover_help};
pub(crate) use user_equations::apply_fit_user_equation_intent;

use compare::{FitCompareTabCtx, render_fit_compare_tab};
use constrain_initial::{render_fit_constrain_tab, render_fit_initial_tab};
use helpers::{
    FitSyncCtx, clear_fit_parameter_drafts, compute_fit_alerts, count_tab_modifications, edit_fit_draft, format_active_constraints_banner_clause,
    resolve_fit_source_sheet, resolve_parameter_names, sync_fit_modal_state, sync_summary_parameter_for_fit,
};
use model_data::{FitModelTabCtx, render_fit_data_tab, render_fit_model_tab};
use output::render_fit_output_tab;
use range_weight::{render_fit_range_tab, render_fit_weight_tab};

/// Core tabs of the `Nonlinear Curve Fitting` parameter modal (`gui-layout-spec.md` §8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FitModalTab {
    Data,
    #[default]
    Model,
    Compare,
    Constrain,
    InitialValues,
    Range,
    Weight,
    Output,
}

impl FitModalTab {
    /// Core 7 tabs in §8.9 order (`Data` prepended dynamically on MV tables).
    pub const CORE_SEVEN: [Self; 7] = [Self::Model, Self::Compare, Self::Constrain, Self::InitialValues, Self::Range, Self::Weight, Self::Output];

    /// Canonical tab slug (`fit.tab.<slug>`).
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Model => "model",
            Self::Compare => "compare",
            Self::Constrain => "constraints",
            Self::InitialValues => "initial_values",
            Self::Range => "weights_range",
            Self::Weight => "weight",
            Self::Output => "output",
        }
    }

    /// Localized tab label across all 16 locales.
    #[must_use]
    pub fn localized_label(self, locale: &str) -> &'static str {
        match self {
            Self::Data => tr(locale, "fit.tab.data"),
            Self::Model => tr(locale, "fit.tab.model"),
            Self::Compare => tr(locale, "fit_params.tab.compare"),
            Self::Constrain => tr(locale, "fit.tab.constrain"),
            Self::InitialValues => tr(locale, "fit_params.tab.initial_values"),
            Self::Range => tr(locale, "fit.tab.range"),
            Self::Weight => tr(locale, "fit.tab.weight"),
            Self::Output => tr(locale, "fit.tab.output"),
        }
    }

    /// Map legacy `fit_params` or §8.9 tab slugs into [`FitModalTab`].
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "data" => Some(Self::Data),
            "model" | "equation" => Some(Self::Model),
            "compare" => Some(Self::Compare),
            "constrain" | "constraints" => Some(Self::Constrain),
            "initial_values" | "initial" => Some(Self::InitialValues),
            "range" | "weights_range" => Some(Self::Range),
            "weight" | "weights" => Some(Self::Weight),
            "output" | "confidence" | "diagnostics" => Some(Self::Output),
            _ => None,
        }
    }
}

/// Memoization key for [`curvebook_fit::detect_dose_response_x_scale_mismatch`] (`CB-451`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DoseResponseXScaleCacheKey {
    pub sheet_id: curvebook_doc::SheetId,
    pub mutation_seq: u64,
    pub equation_id: String,
    pub x_range_bits: Option<(Option<u64>, Option<u64>)>,
    pub mv_x_columns: Vec<usize>,
}

impl DoseResponseXScaleCacheKey {
    pub(crate) fn new(
        sheet_id: &curvebook_doc::SheetId,
        mutation_seq: u64,
        equation_id: &str,
        x_range_filter: Option<(Option<f64>, Option<f64>)>,
        mv_x_columns: &[usize],
    ) -> Self {
        Self {
            sheet_id: sheet_id.clone(),
            mutation_seq,
            equation_id: equation_id.to_owned(),
            x_range_bits: x_range_filter.map(|(lo, hi)| (lo.map(f64::to_bits), hi.map(f64::to_bits))),
            mv_x_columns: mv_x_columns.to_vec(),
        }
    }
}

/// Cached dose-response X-scale mismatch warning (`CB-451`).
pub(crate) type DoseResponseXScaleCache = Option<(DoseResponseXScaleCacheKey, Option<curvebook_fit::RawXScaleWarning>)>;

/// Memoized lookup for [`curvebook_fit::detect_dose_response_x_scale_mismatch`] (`CB-451`).
pub(crate) fn cached_dose_response_x_scale_warning(
    cache: &mut DoseResponseXScaleCache,
    doc: &curvebook_doc::ProjectDocument,
    mutation_seq: u64,
    src: &curvebook_doc::SheetId,
    equation_id: &str,
    x_range_filter: Option<(Option<f64>, Option<f64>)>,
    mv_x_columns: &[usize],
) -> Option<curvebook_fit::RawXScaleWarning> {
    let key = DoseResponseXScaleCacheKey::new(src, mutation_seq, equation_id, x_range_filter, mv_x_columns);
    if let Some((cached_key, cached_warn)) = cache.as_ref()
        && *cached_key == key
    {
        return cached_warn.clone();
    }
    let xs = collect_sheet_active_x_values(doc, src, x_range_filter, mv_x_columns);
    let warn = curvebook_fit::detect_dose_response_x_scale_mismatch(equation_id, &xs);
    *cache = Some((key, warn.clone()));
    warn
}

/// Cheap, cloneable result of compiling the custom-equation draft (`CB-1046`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DslCompileSummary {
    pub kind: curvebook_fit::DslEquationKind,
    pub param_names: Vec<String>,
    pub warnings: Vec<curvebook_fit::dsl::DslCompileWarning>,
}

/// Last DSL compile keyed by source text, so the same draft is compiled once instead of 3-4x per frame.
pub(crate) type DslCompileCache = Option<(String, Result<DslCompileSummary, String>)>;

/// Memoized initial-guess heuristics keyed by `(mutation_seq, sheet, analysed data selection, fit spec)`
/// (`CB-1046`). The data selection is part of the key because pending-create sessions share one draft
/// id and the Analyze dialog's sheet / data-set choice does not bump `mutation_seq` (`CB-1153`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InitialGuessCache {
    pub mutation_seq: u64,
    pub result_sheet_id: SheetId,
    pub source_sheet_id: Option<SheetId>,
    pub selected_data_sets: Vec<usize>,
    pub nl: NonlinearFitSpec,
    pub has_data: bool,
    pub heuristic_vals: Vec<f64>,
}

/// Compile `source` at most once per distinct draft text (`CB-1046`).
pub(crate) fn cached_dsl_compile(cache: &std::cell::RefCell<DslCompileCache>, source: &str) -> Result<DslCompileSummary, String> {
    let mut slot = cache.borrow_mut();
    if let Some((cached_src, res)) = slot.as_ref()
        && cached_src == source
    {
        return res.clone();
    }
    use curvebook_fit::ParametricModel as _;
    let res = curvebook_fit::CompiledDslModel::compile("custom", source)
        .map(|m| DslCompileSummary { kind: m.kind(), param_names: m.param_names().to_vec(), warnings: m.warnings().to_vec() })
        .map_err(|e| e.to_string());
    *slot = Some((source.to_owned(), res.clone()));
    res
}

/// Memoized inline constant-hook options keyed by `(mutation_seq, result_sheet_id, param, decimal_separator)`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InlineHookOptionsCache {
    pub mutation_seq: u64,
    pub result_sheet_id: SheetId,
    pub param_name: String,
    pub decimal_separator: char,
    pub options: Vec<crate::dialogs_canvas::AvailableHookOption>,
}

/// Session-scoped memory of earlier comparison choices so toggling `Fit one model only` or
/// switching comparison questions and coming back preserves non-default settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RememberedFitComparison {
    pub comparison_question: Option<curvebook_doc::ModelComparisonQuestion>,
    pub alt_equation_id: Option<String>,
    pub shared_params: Option<Vec<String>>,
    pub theoretical: Option<(String, f64)>,
}

/// Persistent transient UI state for `render_fit_modal` and `render_hook_constant_modal`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FitModalEguiState {
    pub active_tab: FitModalTab,
    pub model_search: String,
    pub compare_search: String,
    pub compare_theoretical_draft: String,
    pub active_category_filter: Option<EquationCategory>,
    pub last_scrolled_equation_id: Option<String>,
    pub last_builtin_equation_id: Option<String>,
    pub custom_equation_draft: String,
    pub custom_dsl_enabled: bool,
    pub previous_dsl_draft_before_preset: Option<String>,
    /// Parameter rules that went with `previous_dsl_draft_before_preset`.
    pub previous_dsl_rules_before_preset: dsl_editor::DslRules,
    pub dsl_fn_browser_open: bool,
    pub dsl_fn_search: String,
    pub dsl_selected_fn: Option<String>,
    pub hook_search_draft: String,
    pub open_session_sheet_id: Option<String>,
    pub open_session_decimal_sep: Option<char>,
    pub open_generation: u64,
    pub last_open_session_seq: u64,
    pub r2_threshold_draft: String,
    pub expand_info_branch: bool,
    pub expand_analysis_branch: bool,
    pub expand_document_branch: bool,
    pub x_min_draft: String,
    pub x_max_draft: String,
    pub initial_override_drafts: BTreeMap<String, String>,
    pub lower_bound_drafts: BTreeMap<String, String>,
    pub upper_bound_drafts: BTreeMap<String, String>,
    pub constant_drafts: BTreeMap<String, String>,
    pub remembered_constants: BTreeMap<String, f64>,
    pub remembered_comparison: RememberedFitComparison,
    pub remembered_parameter_contrasts: Option<curvebook_doc::CurveParameterContrastSpec>,
    pub remembered_x_range_filter: Option<(Option<f64>, Option<f64>)>,
    pub remembered_rout_fdr_q_percent: Option<f64>,
    pub remembered_fit_flag_rules: Option<curvebook_doc::FitFlagRules>,
    pub relational_margin_drafts: Vec<String>,
    pub user_equations: Vec<curvebook_engine::UserEquationEntry>,
    pub user_equations_loaded: bool,
    /// Last equation deleted while the dialog is open, for the Restore button.
    pub deleted_user_equation: Option<curvebook_engine::UserEquationEntry>,
    pub selected_user_equation_id: Option<String>,
    pub user_eq_name_draft: String,
    pub user_eq_id_draft: String,
    pub user_eq_category_draft: String,
    pub user_eq_overwrite: bool,
    pub user_eq_status_message: Option<String>,
    pub user_eq_error_message: Option<String>,
    pub confidence_error: Option<String>,
    pub output_advanced_open: bool,
    pub weight_advanced_open: bool,
    pub show_method_reference: bool,
    pub method_reference_focus: Option<super::ui_kit::MethodReferenceDrillUp>,
    pub inline_hook_param: Option<String>,
    pub(crate) dose_response_x_scale_cache: DoseResponseXScaleCache,
    pub(crate) dsl_compile_cache: std::cell::RefCell<DslCompileCache>,
    pub(crate) initial_guess_cache: Option<InitialGuessCache>,
    pub(crate) inline_hook_options_cache: Option<InlineHookOptionsCache>,
}

/// Reset transient per-session drafts on `FitModalEguiState`.
pub(crate) fn reset_session_drafts(state: &mut FitModalEguiState) {
    state.open_session_sheet_id = None;
    state.open_session_decimal_sep = None;
    state.model_search.clear();
    state.compare_search.clear();
    state.compare_theoretical_draft.clear();
    state.active_category_filter = None;
    state.last_scrolled_equation_id = None;
    state.last_builtin_equation_id = None;
    state.hook_search_draft.clear();
    state.custom_dsl_enabled = false;
    state.custom_equation_draft.clear();
    state.previous_dsl_draft_before_preset = None;
    state.previous_dsl_rules_before_preset = Default::default();
    state.dsl_fn_browser_open = false;
    state.dsl_fn_search.clear();
    state.dsl_selected_fn = None;
    state.r2_threshold_draft.clear();
    state.x_min_draft.clear();
    state.x_max_draft.clear();
    state.initial_override_drafts.clear();
    state.lower_bound_drafts.clear();
    state.upper_bound_drafts.clear();
    state.constant_drafts.clear();
    state.remembered_constants.clear();
    state.remembered_comparison = RememberedFitComparison::default();
    state.remembered_parameter_contrasts = None;
    state.remembered_x_range_filter = None;
    state.remembered_rout_fdr_q_percent = None;
    state.remembered_fit_flag_rules = None;
    state.relational_margin_drafts.clear();
    state.user_equations_loaded = false;
    state.deleted_user_equation = None;
    state.selected_user_equation_id = None;
    state.user_eq_name_draft.clear();
    state.user_eq_id_draft.clear();
    state.user_eq_category_draft.clear();
    state.user_eq_overwrite = false;
    state.user_eq_status_message = None;
    state.user_eq_error_message = None;
    state.confidence_error = None;
    state.output_advanced_open = false;
    state.weight_advanced_open = false;
    state.show_method_reference = false;
    state.method_reference_focus = None;
    state.inline_hook_param = None;
    state.dose_response_x_scale_cache = None;
    state.initial_guess_cache = None;
    state.inline_hook_options_cache = None;
}

pub(super) fn builtin_catalog() -> &'static [EquationCatalogEntry] {
    static CATALOG: OnceLock<Vec<EquationCatalogEntry>> = OnceLock::new();
    CATALOG.get_or_init(list_builtin_equations)
}

/// Return `true` when `ActiveDialog::EditAnalysisParameters` edits a `NonlinearRegression` spec.
#[must_use]
pub fn is_nonlinear_fit_dialog_active(app: &UiApp) -> bool {
    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return false;
    };
    if let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() {
        return matches!(spec.kind, AnalysisKind::NonlinearRegression(_));
    }
    app.document().result_sheet(result_sheet_id).is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::NonlinearRegression(_)))
}

/// Render the 7-tab `Nonlinear Curve Fitting` modal when active.
pub fn render_fit_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        reset_session_drafts(state);
        super::ui_kit::dismiss_active_term_definition_popover(ctx);
        return ModalCaptureReport::default();
    };
    let doc = app.document();
    let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref().or_else(|| doc.result_sheet(result_sheet_id).map(|rs| &rs.analysis)) else {
        reset_session_drafts(state);
        super::ui_kit::dismiss_active_term_definition_popover(ctx);
        return ModalCaptureReport::default();
    };
    let AnalysisKind::NonlinearRegression(nl) = &spec.kind else {
        reset_session_drafts(state);
        super::ui_kit::dismiss_active_term_definition_popover(ctx);
        return ModalCaptureReport::default();
    };

    if state.open_session_sheet_id.as_deref() != Some(result_sheet_id.as_str())
        || state.last_open_session_seq != app.canvas_dialogs.edit_params.open_session_seq
    {
        super::ui_kit::dismiss_active_term_definition_popover(ctx);
    }
    sync_fit_modal_state(
        FitSyncCtx { result_sheet_id, doc, ep: &app.canvas_dialogs.edit_params, spec, nl, preset: &app.locale_preset },
        state,
        intents,
    );
    let is_mv = resolve_fit_source_sheet(doc, spec).is_some_and(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_)));
    let mut tabs = Vec::with_capacity(8);
    if is_mv {
        tabs.push(FitModalTab::Data);
    }
    tabs.extend(FitModalTab::CORE_SEVEN);
    if !tabs.contains(&state.active_tab) {
        state.active_tab = FitModalTab::Model;
    }

    let eq_label = if nl.custom_dsl.is_some() {
        format!("Custom DSL: {}", nl.equation_id)
    } else {
        builtin_catalog().iter().find(|e| e.id == nl.equation_id).map_or_else(|| nl.equation_id.clone(), |e| e.name.clone())
    };
    let method_label = match nl.method {
        curvebook_doc::FitMethod::LeastSquares => String::from("Least Squares"),
        curvebook_doc::FitMethod::PoissonDeviance => String::from("Poisson Deviance"),
        curvebook_doc::FitMethod::RobustCauchy => String::from("Robust (Cauchy)"),
        curvebook_doc::FitMethod::RoutOutlierElimination { fdr_q_percent } => format!("ROUT (Q = {fdr_q_percent:.2}%)"),
    };
    let locale = normalize_locale(&app.locale);
    let locale_preset = &app.locale_preset;
    let base_banner = format!("{eq_label}  |  {method_label}  |  {} CI", if nl.profile_likelihood_ci { "Profile-likelihood" } else { "Wald-t" });
    let banner = match format_active_constraints_banner_clause(nl, locale, locale_preset) {
        Some(clause) => format!("{base_banner}  |  {clause}"),
        None => base_banner,
    };
    let param_names = resolve_parameter_names(nl, &state.dsl_compile_cache);
    let (alerts, blocking_error) = compute_fit_alerts(nl, &param_names, state, locale_preset);
    let log_x_warning = if nl.custom_dsl.is_none()
        && let Some(src) = spec.source_sheet_id.as_ref()
    {
        cached_dose_response_x_scale_warning(
            &mut state.dose_response_x_scale_cache,
            doc,
            app.mutation_seq(),
            src,
            &nl.equation_id,
            nl.x_range_filter,
            &nl.mv_x_columns,
        )
    } else {
        None
    };
    let commit_en = blocking_error.as_deref().map_or_else(ControlEnablement::enabled, ControlEnablement::disabled);
    let is_create = app.canvas_dialogs.edit_params.pending_create || doc.result_sheet(result_sheet_id).is_none();
    let viewport = ctx.content_rect();
    let modal_max_h = (viewport.height() - 32.0).clamp_or_lo(240.0, 720.0);
    let compact_footer = (viewport.width() - 56.0).min(788.0) < 360.0;
    let enter_guard = super::ui_kit::ModalEnterGuard::capture(ctx);

    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, app, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.nonlinear_fit", tr(locale, "fit.modal.title"), 820.0, modal_max_h)
            .with_banner(Some(&banner), "edit.resolved_test_banner")
            .with_body_scroll(false)
            .with_footer_reserve(if compact_footer { 78.0 } else { 42.0 }),
        |ui, state, meta, intents| {
            ui.add_space(tokens.metrics.space_xs);
            let tab_ids: Vec<String> = tabs.iter().map(|tab| format!("fit.tab.{}", tab.slug())).collect();
            let tab_labels: Vec<String> = tabs
                .iter()
                .map(|&tab| {
                    let base = tab.localized_label(locale);
                    let modified = count_tab_modifications(tab, spec, nl);
                    if modified > 0 { format!("{base} ({modified})") } else { base.to_owned() }
                })
                .collect();
            let tab_specs: Vec<super::ui_kit::ModalUnderlineTabSpec<'_>> = tab_ids
                .iter()
                .zip(tab_labels.iter())
                .map(|(wid, lbl)| super::ui_kit::ModalUnderlineTabSpec::new(wid.as_str(), lbl.as_str()))
                .collect();
            let current_idx = tabs.iter().position(|&t| t == state.active_tab).unwrap_or(0);
            if let Some(next_idx) = super::ui_kit::modal_underline_tab_bar(ui, tokens, meta, &tab_specs, current_idx, ZLayer::ModalDialog)
                && let Some(&tab) = tabs.get(next_idx)
            {
                state.active_tab = tab;
                intents.push(UiIntent::SetEditParamsActiveTab { tab: tab.slug().into() });
            }
            let mut form = FormCtx::modal(ui, tokens, meta);
            if let Some(warn) = &log_x_warning
                && let Some(alt_id) = render_x_scale_warning_banner(
                    &mut form,
                    XScaleWarningBannerSpec {
                        equation_id: &nl.equation_id,
                        reason: &warn.reason,
                        suggested_equation_id: warn.suggested_equation_id.as_deref(),
                        status_widget_id: "fit.warning.log_x_scale",
                        switch_non_log_widget_id: "fit.warning.switch_non_log",
                        switch_log_widget_id: "fit.warning.switch_log",
                        use_segmented_switch: true,
                    },
                )
            {
                edit_fit_draft(spec, intents, |fit| {
                    fit.equation_id = alt_id;
                    fit.custom_dsl = None;
                    fit.parameter_rules.clear();
                    fit.relational_constraints.clear();
                    sync_summary_parameter_for_fit(fit, &state.dsl_compile_cache);
                });
                state.custom_dsl_enabled = false;
                clear_fit_parameter_drafts(state);
            }
            if !alerts.is_empty() {
                form.ui.add_space(tokens.metrics.space_xs);
                egui::Frame::NONE
                    .fill(tokens.panel_bg)
                    .stroke(Stroke::new(1.0, tokens.error))
                    .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
                    .inner_margin(Vec2::new(tokens.metrics.space_md, tokens.metrics.space_xs))
                    .show(form.ui, |ui| {
                        for (idx, alert) in alerts.iter().enumerate() {
                            render_selectable_status_text(
                                ui,
                                form.meta,
                                ClippedTextSpec {
                                    widget_id: &format!("fit.alert.{idx}"),
                                    role: "alert",
                                    text: alert,
                                    font_size: tokens.metrics.font_ui_small_pt,
                                    color: tokens.error,
                                    z_layer: ZLayer::ModalDialog,
                                    tooltip: Some(alert),
                                    record_meta: true,
                                },
                            );
                        }
                    });
            }
        },
        |ui, state, avail_w, avail_h, meta, intents| {
            let tab_ctx = FitTabCtx { result_sheet_id, doc, spec, nl, param_names: &param_names, locale_preset, mutation_seq: app.mutation_seq() };
            let scroll_w = (avail_w - 18.0).max(160.0);
            let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, tokens);
            egui::ScrollArea::vertical()
                .id_salt(("wave4_body_scroll", "dialog.nonlinear_fit", result_sheet_id.as_str(), state.active_tab.slug()))
                .max_height(avail_h)
                .min_scrolled_height(avail_h)
                .auto_shrink([false, false])
                .scroll_source(egui::scroll_area::ScrollSource { mouse_wheel: true, scroll_bar: true, ..egui::scroll_area::ScrollSource::NONE })
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    saved_scroll.restore(ui);
                    ui.set_width(scroll_w);
                    ui.set_max_width(scroll_w);
                    if state.show_method_reference {
                        let params_summary = if param_names.is_empty() {
                            String::from("none")
                        } else {
                            param_names.join(", ")
                        };
                        let summary = format!(
                            "Model: {eq_label} | Objective: {method_label} | Parameters: {params_summary}. Parameter estimates minimize the selected residual objective with Levenberg\u{2013}Marquardt optimization."
                        );
                        let focus = state.method_reference_focus.clone();
                        super::stats_modals::render_method_reference_panel(
                            ui,
                            tokens,
                            meta,
                            locale,
                            &summary,
                            focus.as_ref(),
                            &mut state.show_method_reference,
                        );
                        if !state.show_method_reference {
                            state.method_reference_focus = None;
                        }
                        ui.add_space(tokens.metrics.space_sm);
                    }
                    match state.active_tab {
                        FitModalTab::Data => render_fit_data_tab(ui, doc, spec, nl, tokens, meta, intents),
                        FitModalTab::Model => render_fit_model_tab(
                            ctx,
                            ui,
                            FitModelTabCtx { spec, nl, param_names: &param_names, avail_h },
                            state,
                            tokens,
                            meta,
                            intents,
                        ),
                        FitModalTab::Compare => render_fit_compare_tab(
                            ui,
                            &FitCompareTabCtx { doc: Some(doc), spec, nl, param_names: &param_names, locale, locale_preset },
                            state,
                            tokens,
                            meta,
                            intents,
                        ),
                        FitModalTab::Constrain => render_fit_constrain_tab(ctx, ui, &tab_ctx, state, tokens, meta, intents),
                        FitModalTab::InitialValues => render_fit_initial_tab(ui, &tab_ctx, state, tokens, meta, intents),
                        FitModalTab::Range => render_fit_range_tab(ui, &tab_ctx, state, tokens, meta, intents),
                        FitModalTab::Weight => render_fit_weight_tab(ui, &tab_ctx, locale, state, tokens, meta, intents),
                        FitModalTab::Output => render_fit_output_tab(ui, &tab_ctx, locale, state, tokens, meta, intents),
                    }
                });
            saved_scroll.restore(ui);
        },
        |ui, _footer_state, meta, intents| {
            let footer_spec = super::ui_kit::AnalysisParamFooterSpec {
                locale,
                is_create_mode: is_create,
                show_method_reference: false,
                method_reference_open: false,
                ok_enablement: commit_en.clone(),
                apply_enablement: commit_en.clone(),
            };
            dispatch_analysis_param_footer(ui, tokens, meta, &footer_spec, None, intents);
        },
    );

    if let Some(drill_up) = super::ui_kit::take_method_reference_drill_up(ctx) {
        state.show_method_reference = true;
        state.method_reference_focus = Some(drill_up);
        ctx.request_repaint();
    }

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        if state.inline_hook_param.is_some() {
            state.inline_hook_param = None;
        } else if state.show_method_reference {
            state.show_method_reference = false;
            state.method_reference_focus = None;
        } else {
            let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
    } else if enter_guard.consume_submit_enter(ctx, blocking_error.is_none()) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL | Modifiers::SHIFT, Key::Tab)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::PageUp)
    {
        step_fit_tab(&tabs, state, -1, intents);
    } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::Tab)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::PageDown)
    {
        step_fit_tab(&tabs, state, 1, intents);
    }

    capture
}

pub(super) struct FitTabCtx<'a> {
    pub(super) result_sheet_id: &'a SheetId,
    pub(super) doc: &'a ProjectDocument,
    pub(super) spec: &'a curvebook_doc::AnalysisSpec,
    pub(super) nl: &'a NonlinearFitSpec,
    pub(super) param_names: &'a [String],
    pub(super) locale_preset: &'a LocalePreset,
    pub(super) mutation_seq: u64,
}

fn step_fit_tab(tabs: &[FitModalTab], state: &mut FitModalEguiState, dir: isize, intents: &mut PendingUiIntents) {
    if tabs.is_empty() {
        return;
    }
    let len = tabs.len() as isize;
    let cur = tabs.iter().position(|&t| t == state.active_tab).unwrap_or(0) as isize;
    let next = tabs[(cur + dir).rem_euclid(len) as usize];
    state.active_tab = next;
    intents.push(UiIntent::SetEditParamsActiveTab { tab: next.slug().into() });
}

#[cfg(test)]
mod dsl_cache_tests {
    use super::*;

    #[test]
    fn issue_cb909_dsl_compile_is_memoized_per_source() {
        let cache = std::cell::RefCell::new(None);
        let ok = cached_dsl_compile(&cache, "Y = Top * X / (Kd + X)").expect("valid DSL compiles");
        assert!(ok.param_names.iter().any(|p| p == "Kd"));
        assert_eq!(cache.borrow().as_ref().map(|(s, _)| s.as_str()), Some("Y = Top * X / (Kd + X)"));
        assert_eq!(cached_dsl_compile(&cache, "Y = Top * X / (Kd + X)"), Ok(ok));
        assert!(cached_dsl_compile(&cache, "Y = = ").is_err(), "invalid source must report an error");
        assert_eq!(cache.borrow().as_ref().map(|(s, _)| s.as_str()), Some("Y = = "));
        let warned = cached_dsl_compile(&cache, "Y = e * X").expect("reserved lowercase e still compiles with warning");
        assert!(!warned.warnings.is_empty(), "lowercase `e` must record a DslCompileWarning");
    }
}
