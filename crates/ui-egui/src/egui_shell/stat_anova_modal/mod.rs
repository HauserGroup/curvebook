//! Standardized `Parameters: One-Way ANOVA` (`Cmd/Ctrl+Shift+P` / `EditAnalysisParameters`) modal
//! view in `egui 0.37` (`R15.2`, `gui-layout-spec.md` §8.8).
//!
//! Displays the live Dynamic Resolved-Test Banner, 5-tab keyboard-navigable parameter tabs with
//! hover disabled-reasons on blocked tabs, clean-room vector experimental-design schematics,
//! declarative `R1`–`R4`/`R9` predicates keeping disabled controls visible with unlock tooltips,
//! legacy `edit.*`/`modal.*` widget ID parity, all 14 `BETA_ACTIVE_LOCALES`, and `100%`
//! `ZLayer::ModalBackdrop` outside click/wheel capture.

mod design_tab;
mod helpers;
mod multiple_comparisons;
mod options_diagnostics;
#[cfg(test)]
mod tests;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, MixedModelDfMethod, MultiplicityMethod, OneWayAnovaSpec, OneWayMethod, PValueFormat, ProjectDocument,
    ResidualCovariance, SheetId,
};
use egui::{Context, Id, Key, Modifiers, Rect, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{ControlEnablement, evaluate_dialog_button_for_app, is_reml_mixed_effects_active, r1_repeated_measures_tab};

use super::form_ctx::FormCtx;
use super::inspect_bridge::ModalCaptureReport;
use super::ui_kit::{ModalFrameCtx, ModalScrollMode, ModalShellSpec, show_modal_shell};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

pub use helpers::multiplicity_hover_help;
pub(super) use helpers::{
    ClippedTextSpec, column_titles_for_draft, post_hoc_banner_name, render_clipped_text, render_selectable_status_text, xy_with_x_column_titles,
};

use design_tab::{render_tab_experimental_design, render_tab_repeated_measures};
use helpers::{localized_modal_title, tab_label};
use multiple_comparisons::{is_non_default_secondary_post_hoc_method, render_tab_multiple_comparisons};
use options_diagnostics::{render_tab_options, render_tab_residuals};

/// Five parameter tabs defined for the standardized One-Way ANOVA modal (`gui-layout-spec.md` §8.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AnovaModalTab {
    #[default]
    ExperimentalDesign,
    AssumptionsAndTest,
    MultipleComparisons,
    Options,
    ResidualsAndPlots,
}

impl AnovaModalTab {
    /// Ordered tabs exposed in the keyboard-navigable tab strip.
    pub const ALL: [Self; 5] =
        [Self::ExperimentalDesign, Self::AssumptionsAndTest, Self::MultipleComparisons, Self::Options, Self::ResidualsAndPlots];

    /// Canonical lowercase tab slug matching `EditAnalysisParametersState::active_tab` / `stat_params`.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::ExperimentalDesign => "design",
            Self::AssumptionsAndTest => "assumptions",
            Self::MultipleComparisons => "post_hoc",
            Self::Options => "options",
            Self::ResidualsAndPlots => "residuals",
        }
    }

    /// Canonical `edit.tab.<id>` suffix shared with `inspect.rs` and `modal_predicates.rs`.
    #[must_use]
    pub const fn legacy_id(self) -> &'static str {
        match self {
            Self::ExperimentalDesign => "experimental_design",
            Self::AssumptionsAndTest => "repeated_measures",
            Self::MultipleComparisons => "multiple_comparisons",
            Self::Options => "options",
            Self::ResidualsAndPlots => "diagnostics",
        }
    }

    /// Parse a tab slug into [`AnovaModalTab`], defaulting unknown values to `None`.
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "design" | "experimental_design" => Some(Self::ExperimentalDesign),
            "assumptions" | "test" | "assumptions_and_test" | "repeated_measures" | "factor_settings" => Some(Self::AssumptionsAndTest),
            "post_hoc" | "multiple_comparisons" | "comparisons" => Some(Self::MultipleComparisons),
            "options" => Some(Self::Options),
            "residuals" | "plots" | "residuals_and_plots" | "diagnostics" | "diagnostics_residuals" => Some(Self::ResidualsAndPlots),
            _ => None,
        }
    }
}

/// Cached result of filtering the selected-pairs picker so scrolling and toggling
/// stay O(visible) without rescanning O(n^2) pairs every frame (`T1E-4`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectedPairsFilterCache {
    pub filter_lower: String,
    pub active_cols: Vec<usize>,
    pub titles_fingerprint: u64,
    pub pairs: Vec<(usize, usize)>,
}

/// Persistent transient UI state for [`render_one_way_anova_modal`].
#[derive(Debug, Clone, PartialEq)]
pub struct AnovaModalEguiState {
    pub active_tab: AnovaModalTab,
    pub show_method_reference: bool,
    pub method_reference_focus: Option<super::ui_kit::MethodReferenceDrillUp>,
    pub last_resolved_banner: String,
    pub open_session_sheet_id: Option<String>,
    pub selected_pairs_filter: String,
    pub selected_pairs_cache: Option<SelectedPairsFilterCache>,
    pub more_post_hoc_open: bool,
    pub why_welch_open: bool,
    pub numeric_field_errors: std::collections::BTreeMap<String, String>,
    pub open_generation: u64,
    pub last_open_session_seq: u64,
    pub opened_with_legacy_nk: bool,
}

impl Default for AnovaModalEguiState {
    fn default() -> Self {
        Self {
            active_tab: AnovaModalTab::ExperimentalDesign,
            show_method_reference: false,
            method_reference_focus: None,
            last_resolved_banner: String::new(),
            open_session_sheet_id: None,
            selected_pairs_filter: String::new(),
            selected_pairs_cache: None,
            more_post_hoc_open: false,
            why_welch_open: false,
            numeric_field_errors: std::collections::BTreeMap::new(),
            open_generation: 0,
            last_open_session_seq: 0,
            opened_with_legacy_nk: false,
        }
    }
}

/// Returns `true` when `ActiveDialog::EditAnalysisParameters` is open for a One-Way ANOVA analysis.
#[must_use]
pub fn is_one_way_anova_dialog_active(app: &UiApp) -> bool {
    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return false;
    };
    if let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() {
        return matches!(spec.kind, AnalysisKind::OneWayAnova(_));
    }
    app.document().result_sheet(result_sheet_id).is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::OneWayAnova(_)))
}

/// Compute the live Dynamic Resolved-Test Banner text for the active One-Way ANOVA parameters.
#[must_use]
pub fn resolve_one_way_anova_banner(app: &UiApp) -> String {
    let ep = &app.canvas_dialogs.edit_params;
    let reml_active = is_reml_mixed_effects_active(ep, app.document());
    let locale = normalize_locale(&app.locale);
    if let Some(AnalysisKind::OneWayAnova(a)) = ep.draft.as_ref().map(|d| &d.kind) {
        let post_hoc = post_hoc_banner_name(locale, a.multiplicity.method);
        let omnibus = match a.method {
            OneWayMethod::OrdinaryAnova => "Ordinary one-way ANOVA (equal variances)",
            OneWayMethod::WelchAnova => "Welch's ANOVA",
            OneWayMethod::BrownForsytheAndWelch => "Brown\u{2013}Forsythe and Welch ANOVA",
            OneWayMethod::RepeatedMeasures if reml_active => match (a.residual_covariance, a.df_method) {
                (ResidualCovariance::Ar1, MixedModelDfMethod::KenwardRoger) => "Mixed-effects REML (AR(1), Kenward\u{2013}Roger)",
                (ResidualCovariance::Ar1, MixedModelDfMethod::Satterthwaite) => "Mixed-effects REML (AR(1), Satterthwaite)",
                (_, MixedModelDfMethod::KenwardRoger) => "Mixed-effects REML (Kenward\u{2013}Roger)",
                (_, MixedModelDfMethod::Satterthwaite) => "Mixed-effects REML (Satterthwaite)",
            },
            OneWayMethod::RepeatedMeasures => match a.effective_sphericity_correction() {
                curvebook_doc::RmSphericityCorrection::GreenhouseGeisser => "Repeated-measures one-way ANOVA + Greenhouse\u{2013}Geisser",
                curvebook_doc::RmSphericityCorrection::HuynhFeldt => "Repeated-measures one-way ANOVA + Huynh\u{2013}Feldt",
                curvebook_doc::RmSphericityCorrection::None => "Repeated-measures one-way ANOVA (Sphericity assumed)",
            },
            OneWayMethod::KruskalWallis => "Kruskal\u{2013}Wallis test",
            OneWayMethod::Friedman => "Friedman test",
            OneWayMethod::LognormalOrdinary => "Lognormal ordinary one-way ANOVA (equal variances)",
            OneWayMethod::LognormalWelch => "Lognormal Welch's ANOVA",
            OneWayMethod::LognormalWelchBf => "Lognormal Brown\u{2013}Forsythe and Welch ANOVA",
            OneWayMethod::LognormalRepeatedMeasures if reml_active => match (a.residual_covariance, a.df_method) {
                (ResidualCovariance::Ar1, MixedModelDfMethod::KenwardRoger) => "Lognormal mixed-effects REML (AR(1), Kenward\u{2013}Roger)",
                (ResidualCovariance::Ar1, MixedModelDfMethod::Satterthwaite) => "Lognormal mixed-effects REML (AR(1), Satterthwaite)",
                (_, MixedModelDfMethod::KenwardRoger) => "Lognormal mixed-effects REML (Kenward\u{2013}Roger)",
                (_, MixedModelDfMethod::Satterthwaite) => "Lognormal mixed-effects REML (Satterthwaite)",
            },
            OneWayMethod::LognormalRepeatedMeasures => match a.effective_sphericity_correction() {
                curvebook_doc::RmSphericityCorrection::GreenhouseGeisser => "Lognormal RM one-way ANOVA + Greenhouse\u{2013}Geisser",
                curvebook_doc::RmSphericityCorrection::HuynhFeldt => "Lognormal RM one-way ANOVA + Huynh\u{2013}Feldt",
                curvebook_doc::RmSphericityCorrection::None => "Lognormal RM one-way ANOVA (Sphericity assumed)",
            },
            OneWayMethod::TrimmedMeansAnova => "Trimmed-means one-way ANOVA",
        };
        if matches!(a.method, OneWayMethod::RepeatedMeasures)
            && a.effective_sphericity_correction() == curvebook_doc::RmSphericityCorrection::GreenhouseGeisser
            && !reml_active
            && a.multiplicity.method == MultiplicityMethod::TukeyHsd
        {
            return String::from(omnibus);
        }
        return format!("{omnibus} + {post_hoc}");
    }
    match (ep.assume_gaussian, ep.paired_or_matched) {
        (true, false) if ep.welch_correction => String::from("Brown\u{2013}Forsythe and Welch ANOVA + Games\u{2013}Howell"),
        (true, false) => String::from("Ordinary one-way ANOVA + Tukey HSD"),
        (true, true) => String::from("Repeated-measures one-way ANOVA + Greenhouse\u{2013}Geisser"),
        (false, false) => String::from("Kruskal\u{2013}Wallis test + Dunn"),
        (false, true) => String::from("Friedman test + Dunn"),
    }
}

/// Render the `One-Way ANOVA` / `EditAnalysisParameters` modal when open, buffering all changes into `intents`.
pub fn render_one_way_anova_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AnovaModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let banner = resolve_one_way_anova_banner(app);
    state.last_resolved_banner.clone_from(&banner);

    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        reset_inactive_modal_state(ctx, state);
        return ModalCaptureReport { resolved_test_banner: banner, ..ModalCaptureReport::default() };
    };
    let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() else {
        reset_inactive_modal_state(ctx, state);
        return ModalCaptureReport { resolved_test_banner: banner, ..ModalCaptureReport::default() };
    };
    let AnalysisKind::OneWayAnova(anova) = &spec.kind else {
        reset_inactive_modal_state(ctx, state);
        return ModalCaptureReport { resolved_test_banner: banner, ..ModalCaptureReport::default() };
    };

    sync_modal_state_from_app(ctx, app, state, result_sheet_id, spec);

    let locale = normalize_locale(&app.locale);
    let screen_rect = ctx.content_rect();
    let ep = &app.canvas_dialogs.edit_params;
    let doc = app.document();
    let is_create_mode = ep.pending_create || doc.result_sheet(result_sheet_id).is_none();
    let base_ok_enablement = evaluate_dialog_button_for_app(app, "ok").unwrap_or_else(ControlEnablement::enabled);
    let base_apply_enablement = evaluate_dialog_button_for_app(app, "apply").unwrap_or_else(|| base_ok_enablement.clone());
    let first_num_err = state.numeric_field_errors.values().next().cloned();
    let ok_enablement = match first_num_err.as_ref() {
        Some(err) if base_ok_enablement.enabled => ControlEnablement::disabled(err.clone()),
        _ => base_ok_enablement,
    };
    let apply_enablement = match first_num_err.as_ref() {
        Some(err) if base_apply_enablement.enabled => ControlEnablement::disabled(err.clone()),
        _ => base_apply_enablement,
    };
    let (modal_w, modal_h) = compute_modal_dimensions(screen_rect);
    let inner_w = (modal_w - 24.0).max(240.0);
    let inner_h = (modal_h - 24.0).max(180.0);
    let compact_footer = inner_w < 640.0;
    let footer_reserve = if compact_footer { 78.0 } else { 42.0 };
    let title_full = localized_modal_title(locale);
    let prefix = tr(locale, "anova.resolved_prefix");
    let full_banner = format!("{prefix}: {banner}");
    let enter_guard = super::ui_kit::ModalEnterGuard::capture(ctx);

    let mut shell_spec = ModalShellSpec::new(Id::unique("anova_modal.dialog"), "modal.dialog", &title_full);
    shell_spec.scroll_id_salt = Some(Id::unique("anova_modal.body_scroll"));
    shell_spec.min_size = Vec2::new(inner_w, 0.0);
    shell_spec.max_size = Vec2::new(inner_w, inner_h);
    shell_spec.constrain_to_screen = true;
    shell_spec.show_close_x = true;
    shell_spec.banner = Some(&full_banner);
    shell_spec.banner_widget_id = "edit.resolved_test_banner";
    shell_spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: false, gutter_pt: 18.0, always_visible: false };
    shell_spec.fill_scroll_height = false;
    shell_spec.footer_reserve_pt = footer_reserve;

    let mut shared = (state, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        shell_spec,
        &mut shared,
        |ui, meta, (state, intents)| {
            ui.add_space(6.0);
            let mut form = FormCtx::modal(ui, tokens, meta);
            render_modal_tab_strip(&mut form, locale, ep, state, intents);
            form.ui.add_space(6.0);
        },
        |ui, _w, _h, meta, (state, intents)| {
            let mut body_form = FormCtx::modal(ui, tokens, meta);
            if state.show_method_reference {
                render_method_reference_card(&mut body_form, locale, state, anova);
                body_form.ui.add_space(8.0);
            }
            render_tab_contents(
                &mut body_form,
                TabRenderCtx {
                    ep,
                    anova,
                    doc,
                    result_sheet_id,
                    locale,
                    locale_preset: &app.locale_preset,
                    spec_p_fmt: spec.p_value_format,
                    spec_show_stars: spec.show_significance_stars,
                    conf_pct: spec.confidence_level.percent(),
                },
                state,
                intents,
            );
        },
        |ui, meta, (state, intents)| {
            ui.add_space(6.0);
            let mut form = FormCtx::modal(ui, tokens, meta);
            render_modal_footer(
                &mut form,
                ModalFooterCtx { locale, is_create_mode, ok_enablement: &ok_enablement, apply_enablement: &apply_enablement },
                state,
                intents,
            );
        },
    );

    let (state, intents) = shared;
    if out.close_x_clicked {
        super::ui_kit::dismiss_active_term_definition_popover(ctx);
        let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents) {
        super::ui_kit::dismiss_active_term_definition_popover(ctx);
    } else {
        super::ui_kit::render_active_term_definition_popover(ctx, tokens, meta);
        if let Some(drill_up) = super::ui_kit::take_method_reference_drill_up(ctx) {
            state.show_method_reference = true;
            state.method_reference_focus = Some(drill_up);
            ctx.request_repaint();
        }
    }
    let mut report = out.capture;
    report.resolved_test_banner = banner;
    handle_modal_keyboard(ctx, ep, state, intents, enter_guard, ok_enablement.enabled);
    report
}

fn reset_inactive_modal_state(ctx: &Context, state: &mut AnovaModalEguiState) {
    state.open_session_sheet_id = None;
    state.method_reference_focus = None;
    state.selected_pairs_filter.clear();
    state.selected_pairs_cache = None;
    state.more_post_hoc_open = false;
    state.why_welch_open = false;
    state.numeric_field_errors.clear();
    state.opened_with_legacy_nk = false;
    super::ui_kit::dismiss_active_term_definition_popover(ctx);
}

fn compute_modal_dimensions(screen_rect: Rect) -> (f32, f32) {
    let max_w = (screen_rect.width() - 24.0).max(280.0);
    let max_h = (screen_rect.height() - 24.0).max(240.0);
    let target_w = max_w.min(760.0);
    let target_h = max_h.min(680.0);
    (target_w, target_h)
}

fn sync_modal_state_from_app(ctx: &Context, app: &UiApp, state: &mut AnovaModalEguiState, result_sheet_id: &SheetId, spec: &AnalysisSpec) {
    let ep = &app.canvas_dialogs.edit_params;
    let key_last_ep_tab = Id::unique("anova_modal.last_ep_tab");
    let is_create_mode = app.document().result_sheet(result_sheet_id).is_none();

    if state.open_session_sheet_id.as_deref() != Some(result_sheet_id.as_str()) || state.last_open_session_seq != ep.open_session_seq {
        state.open_session_sheet_id = Some(result_sheet_id.as_str().to_owned());
        state.last_open_session_seq = ep.open_session_seq;
        state.open_generation = state.open_generation.wrapping_add(1);
        state.show_method_reference = false;
        state.method_reference_focus = None;
        state.selected_pairs_filter.clear();
        state.selected_pairs_cache = None;
        state.why_welch_open = false;
        state.numeric_field_errors.clear();
        super::ui_kit::dismiss_active_term_definition_popover(ctx);
        state.more_post_hoc_open = !is_create_mode
            && matches!(
                &spec.kind,
                AnalysisKind::OneWayAnova(a) if is_non_default_secondary_post_hoc_method(a.multiplicity.method)
            );
        state.opened_with_legacy_nk = matches!(&spec.kind, AnalysisKind::OneWayAnova(a) if a.multiplicity.method == MultiplicityMethod::NewmanKeuls);
        let rm_tab_enabled = ep.paired_or_matched && ep.assume_gaussian;
        if let Some(tab) = AnovaModalTab::from_slug(&ep.active_tab) {
            state.active_tab = if !rm_tab_enabled && tab == AnovaModalTab::AssumptionsAndTest { AnovaModalTab::ExperimentalDesign } else { tab };
        }
    }

    let rm_tab_enabled = ep.paired_or_matched && ep.assume_gaussian;
    let prev_ep_tab: Option<String> = ctx.data(|d| d.get_temp(key_last_ep_tab));
    if prev_ep_tab.as_deref() != Some(ep.active_tab.as_str()) {
        ctx.data_mut(|d| d.insert_temp(key_last_ep_tab, ep.active_tab.clone()));
        if let Some(tab) = AnovaModalTab::from_slug(&ep.active_tab)
            && (rm_tab_enabled || tab != AnovaModalTab::AssumptionsAndTest)
        {
            state.active_tab = tab;
        }
    }
    if !rm_tab_enabled && state.active_tab == AnovaModalTab::AssumptionsAndTest {
        state.active_tab = AnovaModalTab::ExperimentalDesign;
    }
}

fn handle_modal_keyboard(
    ctx: &Context,
    ep: &EditAnalysisParametersState,
    state: &mut AnovaModalEguiState,
    intents: &mut PendingUiIntents,
    enter_guard: super::ui_kit::ModalEnterGuard,
    ok_enabled: bool,
) {
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        if state.show_method_reference {
            state.show_method_reference = false;
            state.method_reference_focus = None;
        } else {
            let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
        return;
    }

    if enter_guard.consume_submit_enter(ctx, ok_enabled) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
        return;
    }

    let prev_shortcut = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL | Modifiers::SHIFT, Key::Tab)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::PageUp);
    let next_shortcut = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::Tab)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::PageDown);
    if prev_shortcut {
        step_enabled_tab(ep, state, -1, intents);
    } else if next_shortcut {
        step_enabled_tab(ep, state, 1, intents);
    }
}

fn step_enabled_tab(ep: &EditAnalysisParametersState, state: &mut AnovaModalEguiState, dir: isize, intents: &mut PendingUiIntents) {
    let cur = AnovaModalTab::ALL.iter().position(|&t| t == state.active_tab).unwrap_or(0) as isize;
    let len = AnovaModalTab::ALL.len() as isize;
    for offset in 1..=len {
        let idx = ((cur + dir * offset).rem_euclid(len)) as usize;
        let cand = AnovaModalTab::ALL[idx];
        if tab_enablement(ep, cand).enabled {
            state.active_tab = cand;
            intents.push(UiIntent::SetEditParamsActiveTab { tab: cand.legacy_id().to_owned() });
            break;
        }
    }
}

fn tab_enablement(ep: &EditAnalysisParametersState, tab: AnovaModalTab) -> ControlEnablement {
    match tab {
        AnovaModalTab::AssumptionsAndTest => {
            if !ep.paired_or_matched {
                r1_repeated_measures_tab(false)
            } else if !ep.assume_gaussian {
                ControlEnablement::disabled(
                    "Repeated-Measures Sphericity and Mixed-Effects REML apply only to parametric RM ANOVA (not nonparametric Friedman test).",
                )
            } else {
                ControlEnablement::enabled()
            }
        }
        _ => ControlEnablement::enabled(),
    }
}

fn render_modal_tab_strip(
    form: &mut FormCtx<'_>,
    locale: &str,
    ep: &EditAnalysisParametersState,
    state: &mut AnovaModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let tab_data: Vec<(String, &str, ControlEnablement)> =
        AnovaModalTab::ALL.iter().map(|&tab| (format!("edit.tab.{}", tab.legacy_id()), tab_label(locale, tab), tab_enablement(ep, tab))).collect();
    let tab_specs: Vec<super::ui_kit::ModalUnderlineTabSpec<'_>> = tab_data
        .iter()
        .map(|(wid, label, en)| super::ui_kit::ModalUnderlineTabSpec {
            widget_id: wid.as_str(),
            label,
            tooltip: None,
            enabled: en.enabled,
            disabled_reason: en.disabled_reason.as_deref(),
        })
        .collect();
    let current_idx = AnovaModalTab::ALL.iter().position(|&t| t == state.active_tab).unwrap_or(0);
    if let Some(next_idx) = super::ui_kit::modal_underline_tab_bar(form.ui, form.tokens, form.meta, &tab_specs, current_idx, form.z_layer)
        && let Some(&tab) = AnovaModalTab::ALL.get(next_idx)
    {
        state.active_tab = tab;
        intents.push(UiIntent::SetEditParamsActiveTab { tab: tab.legacy_id().to_owned() });
    }
}

struct TabRenderCtx<'a> {
    ep: &'a EditAnalysisParametersState,
    anova: &'a OneWayAnovaSpec,
    doc: &'a ProjectDocument,
    result_sheet_id: &'a SheetId,
    locale: &'a str,
    locale_preset: &'a crate::i18n::LocalePreset,
    spec_p_fmt: PValueFormat,
    spec_show_stars: bool,
    conf_pct: f64,
}

fn render_tab_contents(form: &mut FormCtx<'_>, rc: TabRenderCtx<'_>, state: &mut AnovaModalEguiState, intents: &mut PendingUiIntents) {
    match state.active_tab {
        AnovaModalTab::ExperimentalDesign => render_tab_experimental_design(form, rc, state, intents),
        AnovaModalTab::AssumptionsAndTest => render_tab_repeated_measures(form, rc, intents),
        AnovaModalTab::MultipleComparisons => render_tab_multiple_comparisons(form, rc, state, intents),
        AnovaModalTab::Options => render_tab_options(form, rc, state, intents),
        AnovaModalTab::ResidualsAndPlots => render_tab_residuals(form, rc),
    }
}

fn render_method_reference_card(form: &mut FormCtx<'_>, locale: &str, state: &mut AnovaModalEguiState, anova: &OneWayAnovaSpec) {
    let summary = match anova.method {
        OneWayMethod::OrdinaryAnova => "Ordinary ANOVA partitions total SS = SS_between + SS_within under Gaussian equal-variance assumptions.",
        OneWayMethod::WelchAnova => {
            "Welch's ANOVA compares independent group means without assuming equal variances (Welch, 1951; Delacre et al., 2019)."
        }
        OneWayMethod::BrownForsytheAndWelch => {
            "Welch / Brown\u{2013}Forsythe ANOVA adjusts denominator df for unequal group variances without pooling SD."
        }
        OneWayMethod::RepeatedMeasures => {
            "Repeated-Measures ANOVA removes between-subject variability; Greenhouse\u{2013}Geisser corrects for sphericity violations, or REML fits incomplete blocks."
        }
        OneWayMethod::KruskalWallis => {
            "Kruskal\u{2013}Wallis compares rank sums across independent columns; pair with Dunn's test + Bonferroni/\u{0160}\u{00ed}d\u{00e1}k multiplicity."
        }
        OneWayMethod::Friedman => "Friedman's test ranks observations within matched subject rows across >= 2 treatments.",
        OneWayMethod::LognormalOrdinary => {
            "Lognormal ordinary ANOVA analyzes natural-log-transformed positive data and back-transforms geometric mean ratios."
        }
        OneWayMethod::LognormalWelch => {
            "Lognormal Welch's ANOVA compares natural-log-transformed positive groups without assuming equal log-scale variances and back-transforms geometric mean ratios."
        }
        OneWayMethod::LognormalWelchBf => {
            "Lognormal Welch / Brown\u{2013}Forsythe ANOVA compares natural-log-transformed positive groups without assuming equal log-scale variances."
        }
        OneWayMethod::LognormalRepeatedMeasures => {
            "Lognormal repeated-measures ANOVA analyzes natural-log-transformed positive matched subjects and back-transforms geometric mean ratios."
        }
        OneWayMethod::TrimmedMeansAnova => {
            "Heteroscedastic one-way ANOVA on trimmed means compares trimmed population means across independent groups using Winsorized variances (Wilcox, 2017)."
        }
    };
    let focus = state.method_reference_focus.clone();
    super::stats_modals::render_method_reference_panel(
        form.ui,
        form.tokens,
        form.meta,
        locale,
        summary,
        focus.as_ref(),
        &mut state.show_method_reference,
    );
    if !state.show_method_reference {
        state.method_reference_focus = None;
    }
}

struct ModalFooterCtx<'a> {
    locale: &'a str,
    is_create_mode: bool,
    ok_enablement: &'a ControlEnablement,
    apply_enablement: &'a ControlEnablement,
}

fn render_modal_footer(form: &mut FormCtx<'_>, fc: ModalFooterCtx<'_>, state: &mut AnovaModalEguiState, intents: &mut PendingUiIntents) {
    form.ui.separator();
    form.ui.add_space(4.0);
    let footer_spec = super::ui_kit::AnalysisParamFooterSpec {
        locale: fc.locale,
        is_create_mode: fc.is_create_mode,
        show_method_reference: true,
        method_reference_open: state.show_method_reference,
        ok_enablement: fc.ok_enablement.clone(),
        apply_enablement: fc.apply_enablement.clone(),
    };
    super::stats_modals::dispatch_analysis_param_footer(
        form.ui,
        form.tokens,
        form.meta,
        &footer_spec,
        Some(&mut state.show_method_reference),
        intents,
    );
}
