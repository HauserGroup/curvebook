//! Standardized `Parameters: One-Way ANOVA` (`Cmd/Ctrl+Shift+P` / `EditAnalysisParameters`) modal
//! view in `egui 0.37` (`R15.2`, `gui-layout-spec.md` §8.8).
//!
//! Displays the live Dynamic Resolved-Test Banner, 5-tab keyboard-navigable parameter tabs with
//! hover disabled-reasons on blocked tabs, clean-room vector experimental-design schematics,
//! declarative `R1`–`R4`/`R9` predicates keeping disabled controls visible with unlock tooltips,
//! legacy `edit.*`/`modal.*` widget ID parity, all 14 `BETA_ACTIVE_LOCALES`, and `100%`
//! `ZLayer::ModalBackdrop` outside click/wheel capture.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, MixedModelDfMethod, MultiplicityMethod, OneWayAnovaSpec, OneWayMethod, PValueFormat, ProjectDocument,
    ResidualCovariance, SheetId, TableArchetype,
};
use curvebook_math::SafeClamp;
use egui::{Align2, Color32, Context, CornerRadius, FontId, Id, Key, Modifiers, Order, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::{
    ControlEnablement, is_reml_mixed_effects_active, r1_paired_or_matched_allowed, r1_repeated_measures_tab, r1_sphericity_or_reml_control,
    r1b_post_hoc_option_enabled, r1b_sphericity_correction, r2_assume_gaussian_allowed, r2_one_way_lognormal_allowed, r3_control_column_picker,
    r9_pvalue_precision_spinner, source_table_shape,
};

use super::widgets::{dropdown, paint_icon_button_named};
use super::{FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens, UiIntent};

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
    pub custom_title_draft: String,
    pub confidence_percent_draft: f64,
    pub show_method_reference: bool,
    pub last_resolved_banner: String,
    pub method_saved_as_default: bool,
    pub saved_default_spec: Option<AnalysisSpec>,
    pub open_session_sheet_id: Option<String>,
    pub selected_pairs_filter: String,
    pub selected_pairs_cache: Option<SelectedPairsFilterCache>,
}

impl Default for AnovaModalEguiState {
    fn default() -> Self {
        Self {
            active_tab: AnovaModalTab::ExperimentalDesign,
            custom_title_draft: String::new(),
            confidence_percent_draft: 95.0,
            show_method_reference: false,
            last_resolved_banner: String::new(),
            method_saved_as_default: false,
            saved_default_spec: None,
            open_session_sheet_id: None,
            selected_pairs_filter: String::new(),
            selected_pairs_cache: None,
        }
    }
}

/// Frame geometry and modal capture report emitted by [`render_one_way_anova_modal`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AnovaModalFrameReport {
    pub modal_open: bool,
    pub dialog_rect_pt: Option<Rect>,
    pub outside_click_captured: bool,
    pub outside_wheel_captured: bool,
    pub resolved_test_banner: String,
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

fn post_hoc_method_key(method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::None => "stat_params.post_hoc.none",
        MultiplicityMethod::TukeyHsd => "stat_params.post_hoc.tukey",
        MultiplicityMethod::Dunnett { .. } => "stat_params.post_hoc.dunnett",
        MultiplicityMethod::Sidak => "stat_params.post_hoc.sidak",
        MultiplicityMethod::Bonferroni => "stat_params.post_hoc.bonferroni",
        MultiplicityMethod::HolmBonferroni => "stat_params.post_hoc.holm_bonferroni",
        MultiplicityMethod::Hochberg => "stat_params.post_hoc.hochberg",
        MultiplicityMethod::Hommel => "stat_params.post_hoc.hommel",
        MultiplicityMethod::HolmSidak => "stat_params.post_hoc.holm_sidak",
        MultiplicityMethod::DunnettT3 => "stat_params.post_hoc.dunnett_t3",
        MultiplicityMethod::GamesHowell => "stat_params.post_hoc.games_howell",
        MultiplicityMethod::TamhaneT2 => "stat_params.post_hoc.tamhane_t2",
        MultiplicityMethod::DunnRankSum => "stat_params.post_hoc.dunn",
        MultiplicityMethod::LinearTrend => "stat_params.post_hoc.linear_trend",
        MultiplicityMethod::BenjaminiHochbergFdr => "stat_params.post_hoc.bh",
        MultiplicityMethod::BenjaminiYekutieliFdr => "stat_params.post_hoc.by",
        MultiplicityMethod::TwoStageBkyFdr => "stat_params.post_hoc.bky",
        MultiplicityMethod::NewmanKeuls => "stat_params.post_hoc.newman_keuls",
        MultiplicityMethod::Duncan => "stat_params.post_hoc.duncan",
        MultiplicityMethod::FisherLsd => "stat_params.post_hoc.fisher_lsd",
        MultiplicityMethod::Scheffe => "stat_params.post_hoc.scheffe",
    }
}

fn post_hoc_banner_name(locale: &str, method: MultiplicityMethod) -> &'static str {
    tr(locale, post_hoc_method_key(method))
}

/// Concise, localized one-line hover help explaining each multiple-comparison choice (`R10.49`).
#[must_use]
pub fn multiplicity_hover_help(locale: &str, method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::None => tr(locale, "stat_params.post_hoc.help.none"),
        MultiplicityMethod::TukeyHsd => tr(locale, "stat_params.post_hoc.help.tukey"),
        MultiplicityMethod::Dunnett { .. } => tr(locale, "stat_params.post_hoc.help.dunnett"),
        MultiplicityMethod::DunnRankSum => tr(locale, "stat_params.post_hoc.help.dunn"),
        MultiplicityMethod::Bonferroni => tr(locale, "stat_params.post_hoc.help.bonferroni"),
        MultiplicityMethod::HolmBonferroni => tr(locale, "stat_params.post_hoc.help.holm_bonferroni"),
        MultiplicityMethod::Hochberg => tr(locale, "stat_params.post_hoc.help.hochberg"),
        MultiplicityMethod::Hommel => tr(locale, "stat_params.post_hoc.help.hommel"),
        MultiplicityMethod::Sidak => tr(locale, "stat_params.post_hoc.help.sidak"),
        MultiplicityMethod::HolmSidak => tr(locale, "stat_params.post_hoc.help.holm_sidak"),
        MultiplicityMethod::Duncan => tr(locale, "stat_params.post_hoc.help.duncan"),
        MultiplicityMethod::Scheffe => tr(locale, "stat_params.post_hoc.help.scheffe"),
        MultiplicityMethod::FisherLsd => tr(locale, "stat_params.post_hoc.help.fisher_lsd"),
        MultiplicityMethod::GamesHowell => tr(locale, "stat_params.post_hoc.help.games_howell"),
        MultiplicityMethod::DunnettT3 => tr(locale, "stat_params.post_hoc.help.dunnett_t3"),
        MultiplicityMethod::TamhaneT2 => tr(locale, "stat_params.post_hoc.help.tamhane_t2"),
        MultiplicityMethod::BenjaminiHochbergFdr => tr(locale, "stat_params.post_hoc.help.bh"),
        MultiplicityMethod::TwoStageBkyFdr => tr(locale, "stat_params.post_hoc.help.bky"),
        MultiplicityMethod::BenjaminiYekutieliFdr => tr(locale, "stat_params.post_hoc.help.by"),
        MultiplicityMethod::NewmanKeuls => tr(locale, "stat_params.post_hoc.help.newman_keuls"),
        MultiplicityMethod::LinearTrend => tr(locale, "stat_params.post_hoc.help.linear_trend"),
    }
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
            OneWayMethod::OrdinaryAnova => "Ordinary one-way ANOVA",
            OneWayMethod::BrownForsytheAndWelch => "Brown\u{2013}Forsythe and Welch ANOVA",
            OneWayMethod::RepeatedMeasures { .. } if reml_active => match a.df_method {
                MixedModelDfMethod::KenwardRoger => "Mixed-effects REML (Kenward\u{2013}Roger)",
                MixedModelDfMethod::Satterthwaite => "Mixed-effects REML (Satterthwaite)",
            },
            OneWayMethod::RepeatedMeasures { geisser_greenhouse: true } => "Repeated-measures one-way ANOVA + Geisser\u{2013}Greenhouse",
            OneWayMethod::RepeatedMeasures { geisser_greenhouse: false } => "Repeated-measures one-way ANOVA (Sphericity assumed)",
            OneWayMethod::KruskalWallis => "Kruskal\u{2013}Wallis test",
            OneWayMethod::Friedman => "Friedman test",
            OneWayMethod::LognormalOrdinary => "Lognormal ordinary one-way ANOVA",
            OneWayMethod::LognormalWelchBf => "Lognormal Brown\u{2013}Forsythe and Welch ANOVA",
            OneWayMethod::LognormalRepeatedMeasures { .. } if reml_active => match a.df_method {
                MixedModelDfMethod::KenwardRoger => "Lognormal mixed-effects REML (Kenward\u{2013}Roger)",
                MixedModelDfMethod::Satterthwaite => "Lognormal mixed-effects REML (Satterthwaite)",
            },
            OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: true } => "Lognormal RM one-way ANOVA + Geisser\u{2013}Greenhouse",
            OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false } => "Lognormal RM one-way ANOVA (Sphericity assumed)",
        };
        if matches!(a.method, OneWayMethod::RepeatedMeasures { geisser_greenhouse: true })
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
        (true, true) => String::from("Repeated-measures one-way ANOVA + Geisser\u{2013}Greenhouse"),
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
) -> AnovaModalFrameReport {
    let banner = resolve_one_way_anova_banner(app);
    state.last_resolved_banner.clone_from(&banner);

    let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        state.open_session_sheet_id = None;
        state.selected_pairs_filter.clear();
        state.selected_pairs_cache = None;
        return AnovaModalFrameReport { resolved_test_banner: banner, ..AnovaModalFrameReport::default() };
    };
    let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() else {
        state.open_session_sheet_id = None;
        state.selected_pairs_filter.clear();
        state.selected_pairs_cache = None;
        return AnovaModalFrameReport { resolved_test_banner: banner, ..AnovaModalFrameReport::default() };
    };
    let AnalysisKind::OneWayAnova(anova) = &spec.kind else {
        state.open_session_sheet_id = None;
        state.selected_pairs_filter.clear();
        state.selected_pairs_cache = None;
        return AnovaModalFrameReport { resolved_test_banner: banner, ..AnovaModalFrameReport::default() };
    };

    sync_modal_state_from_app(ctx, app, state, result_sheet_id, spec, intents);

    let locale = normalize_locale(&app.locale);
    let screen_rect = ctx.content_rect();
    let backdrop_scrim = tokens.scrim;

    // 1. ZLayer::ModalBackdrop (Order::Middle): 100% outside click & wheel absorption.
    let backdrop_area =
        egui::Area::new(Id::unique("anova_modal.backdrop")).fixed_pos(screen_rect.min).order(Order::Middle).interactable(true).show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen_rect.size(), Sense::click_and_drag());
            ui.painter().rect_filled(rect, CornerRadius::ZERO, backdrop_scrim);
            resp
        });

    let ep = &app.canvas_dialogs.edit_params;
    let doc = app.document();
    let is_create_mode = doc.result_sheet(result_sheet_id).is_none();
    let (modal_w, modal_h) = compute_modal_dimensions(screen_rect);
    let dialog_rect = Rect::from_center_size(screen_rect.center(), Vec2::new(modal_w, modal_h)).intersect(screen_rect);
    let inner_w = (dialog_rect.width() - 24.0).max(240.0);
    let inner_h = (dialog_rect.height() - 24.0).max(180.0);
    let compact_footer = inner_w < 640.0;
    let footer_reserve = if compact_footer { 78.0 } else { 42.0 };
    let title_full = localized_modal_title(locale);
    let title_for_ak = title_full.clone();

    let mut report = AnovaModalFrameReport { modal_open: true, resolved_test_banner: banner.clone(), ..AnovaModalFrameReport::default() };
    let wants_kb_before = ctx.egui_wants_keyboard_input();

    let frame = egui::Frame::window(&ctx.global_style())
        .fill(tokens.surface_bg)
        .stroke(Stroke::new(1.5, tokens.accent))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_lg))
        .inner_margin(egui::Margin::same(12));

    let dialog_area = egui::Area::new(Id::unique("anova_modal.dialog"))
        .order(Order::Foreground)
        .fixed_pos(dialog_rect.min)
        .default_size(dialog_rect.size())
        .show(ctx, |ui| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(dialog_rect), |ui| {
                ui.set_clip_rect(dialog_rect);
                ui.set_min_size(dialog_rect.size());
                ui.set_max_size(dialog_rect.size());

                // Register the dialog AccessKit root BEFORE inner widgets so child buttons/inputs win all hover/click hit-tests.
                let dlg_a11y = ui.interact(dialog_rect, Id::unique("anova_modal.a11y_dialog"), Sense::hover());
                dlg_a11y.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Dialog, true, title_for_ak.clone()));

                let frame_resp = frame
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.set_max_width(inner_w);
                        ui.set_min_height(inner_h);
                        ui.set_max_height(inner_h);
                        ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();

                        render_modal_header_and_banner(ui, locale, tokens, &banner, meta, intents);
                        ui.add_space(6.0);
                        render_modal_tab_strip(ui, locale, tokens, ep, state, meta, intents);
                        ui.add_space(6.0);

                        let body_h = (ui.available_height() - footer_reserve).max(76.0);

                        egui::ScrollArea::vertical()
                            .id_salt("anova_modal.body_scroll")
                            .max_height(body_h)
                            .min_scrolled_height(body_h)
                            .auto_shrink([false, false])
                            .scroll_source(egui::scroll_area::ScrollSource {
                                mouse_wheel: true,
                                scroll_bar: true,
                                ..egui::scroll_area::ScrollSource::NONE
                            })
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .show(ui, |ui| {
                                let scroll_w = (inner_w - 18.0).max(160.0);
                                ui.set_width(scroll_w);
                                ui.set_max_width(scroll_w);
                                if state.show_method_reference {
                                    render_method_reference_card(ui, locale, tokens, state, anova, meta);
                                    ui.add_space(8.0);
                                }
                                render_tab_contents(
                                    ui,
                                    TabRenderCtx {
                                        app,
                                        ep,
                                        anova,
                                        doc,
                                        result_sheet_id,
                                        locale,
                                        tokens,
                                        spec_p_fmt: spec.p_value_format,
                                        conf_pct: spec.confidence_level.percent(),
                                    },
                                    state,
                                    meta,
                                    intents,
                                );
                            });

                        ui.add_space(6.0);
                        render_modal_footer(
                            ui,
                            ModalFooterCtx { locale, tokens, spec, apply_enabled: !is_create_mode && doc.result_sheet(result_sheet_id).is_some() },
                            state,
                            meta,
                            intents,
                        );
                    })
                    .response;
                (dlg_a11y, frame_resp)
            })
            .inner
        });

    let (dlg_a11y, frame_resp) = dialog_area.inner;
    let actual_dialog_rect = frame_resp.rect.intersect(dialog_rect);
    let actual_dialog_rect = if actual_dialog_rect.is_positive() { actual_dialog_rect } else { dialog_rect };
    report.dialog_rect_pt = Some(actual_dialog_rect);

    meta.record(FrameInspectNodeMeta {
        egui_id: backdrop_area.inner.id,
        accesskit_id: backdrop_area.inner.id.accesskit_id(),
        widget_id: String::from("modal.backdrop"),
        role: String::from("backdrop"),
        label: String::from("Modal Backdrop"),
        command_id: None,
        value: None,
        enabled: true,
        disabled_reason: None,
        unclipped_rect: screen_rect,
        clipped_rect: screen_rect,
        z_layer: ZLayer::ModalBackdrop,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });

    meta.record(FrameInspectNodeMeta {
        egui_id: dlg_a11y.id,
        accesskit_id: dlg_a11y.id.accesskit_id(),
        widget_id: String::from("modal.dialog"),
        role: String::from("dialog"),
        label: title_full,
        command_id: None,
        value: None,
        enabled: true,
        disabled_reason: None,
        unclipped_rect: actual_dialog_rect,
        clipped_rect: screen_rect.intersect(actual_dialog_rect),
        z_layer: ZLayer::ModalDialog,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });

    handle_modal_capture_and_keyboard(ctx, actual_dialog_rect, ep, state, intents, &mut report, wants_kb_before);
    report
}

pub(super) fn compute_modal_dimensions(screen_rect: Rect) -> (f32, f32) {
    let max_w = (screen_rect.width() - 24.0).max(280.0);
    let max_h = (screen_rect.height() - 24.0).max(240.0);
    let target_w = max_w.min(760.0);
    let target_h = max_h.min(560.0);
    (target_w, target_h)
}

fn sync_modal_state_from_app(
    ctx: &Context,
    app: &UiApp,
    state: &mut AnovaModalEguiState,
    result_sheet_id: &SheetId,
    spec: &AnalysisSpec,
    intents: &mut PendingUiIntents,
) {
    let ep = &app.canvas_dialogs.edit_params;
    let conf_pct = spec.confidence_level.percent();
    let key_last_ep_tab = Id::unique("anova_modal.last_ep_tab");
    let is_create_mode = app.document().result_sheet(result_sheet_id).is_none();

    if state.open_session_sheet_id.as_deref() != Some(result_sheet_id.as_str()) {
        state.open_session_sheet_id = Some(result_sheet_id.as_str().to_owned());
        state.confidence_percent_draft = conf_pct;
        state.show_method_reference = false;
        state.selected_pairs_filter.clear();
        state.selected_pairs_cache = None;
        if is_create_mode && let Some(saved) = &state.saved_default_spec {
            let mut applied = saved.clone();
            applied.id = spec.id.clone();
            applied.source_sheet_id = spec.source_sheet_id.clone();
            applied.selected_data_sets.clone_from(&spec.selected_data_sets);
            applied.custom_title.clone_from(&spec.custom_title);
            if applied != *spec {
                intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(applied) });
            }
            state.method_saved_as_default = true;
        } else {
            state.method_saved_as_default = state.saved_default_spec.as_ref().is_some_and(|saved| {
                saved.kind == spec.kind && saved.confidence_level == spec.confidence_level && saved.p_value_format == spec.p_value_format
            });
        }
        if let Some(tab) = AnovaModalTab::from_slug(&ep.active_tab) {
            state.active_tab =
                if !ep.paired_or_matched && tab == AnovaModalTab::AssumptionsAndTest { AnovaModalTab::ExperimentalDesign } else { tab };
        }
    } else {
        state.method_saved_as_default = state.saved_default_spec.as_ref().is_some_and(|saved| {
            saved.kind == spec.kind && saved.confidence_level == spec.confidence_level && saved.p_value_format == spec.p_value_format
        });
    }

    let prev_ep_tab: Option<String> = ctx.data(|d| d.get_temp(key_last_ep_tab));
    if prev_ep_tab.as_deref() != Some(ep.active_tab.as_str()) {
        ctx.data_mut(|d| d.insert_temp(key_last_ep_tab, ep.active_tab.clone()));
        if let Some(tab) = AnovaModalTab::from_slug(&ep.active_tab)
            && (ep.paired_or_matched || tab != AnovaModalTab::AssumptionsAndTest)
        {
            state.active_tab = tab;
        }
    }
    if !ep.paired_or_matched && state.active_tab == AnovaModalTab::AssumptionsAndTest {
        state.active_tab = AnovaModalTab::ExperimentalDesign;
    }
}

fn handle_modal_capture_and_keyboard(
    ctx: &Context,
    dialog_rect: Rect,
    ep: &EditAnalysisParametersState,
    state: &mut AnovaModalEguiState,
    intents: &mut PendingUiIntents,
    report: &mut AnovaModalFrameReport,
    wants_kb_before: bool,
) {
    let pointer_pos = ctx.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
    let outside_pointer = pointer_pos.is_some_and(|p| !dialog_rect.contains(p));
    let any_click_outside = outside_pointer
        && ctx.input(|i| {
            i.pointer.primary_clicked()
                || i.pointer.secondary_clicked()
                || i.events.iter().any(|ev| matches!(ev, egui::Event::PointerButton { pos, pressed: false, .. } if !dialog_rect.contains(*pos)))
        });
    if any_click_outside {
        report.outside_click_captured = true;
    }

    let has_wheel = ctx.input(|i| i.smooth_scroll_delta.length_sq() > 0.0 || i.events.iter().any(|ev| matches!(ev, egui::Event::MouseWheel { .. })));
    if has_wheel && (outside_pointer || pointer_pos.is_none()) {
        ctx.input_mut(|i| {
            i.smooth_scroll_delta = Vec2::ZERO;
            i.events.retain(|ev| !matches!(ev, egui::Event::MouseWheel { .. }));
        });
        report.outside_wheel_captured = true;
    }

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if state.show_method_reference {
            state.show_method_reference = false;
        } else {
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
        return;
    }

    let wants_text = wants_kb_before || ctx.egui_wants_keyboard_input();
    if !wants_text && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
        return;
    }

    let next_shortcut = ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Tab) || i.consume_key(Modifiers::CTRL, Key::PageDown));
    let prev_shortcut = ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) || i.consume_key(Modifiers::CTRL, Key::PageUp));
    if next_shortcut {
        step_enabled_tab(ep, state, 1, intents);
    } else if prev_shortcut {
        step_enabled_tab(ep, state, -1, intents);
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
        AnovaModalTab::AssumptionsAndTest => r1_repeated_measures_tab(ep.paired_or_matched),
        _ => ControlEnablement::enabled(),
    }
}

fn render_modal_header_and_banner(
    ui: &mut Ui,
    locale: &str,
    tokens: &Tokens,
    banner: &str,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let title = localized_modal_title(locale);
    let header_w = ui.available_width().max(120.0);
    ui.horizontal(|ui| {
        let close_reserve = 28.0;
        let title_w = (header_w - close_reserve).max(80.0);
        ui.allocate_ui(Vec2::new(title_w, 22.0), |ui| {
            render_clipped_text(
                ui,
                meta,
                ClippedTextSpec {
                    widget_id: "modal.title",
                    role: "label",
                    text: &title,
                    font_size: 14.5,
                    color: tokens.text_strong,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: None,
                    record_meta: false,
                },
            );
        });
        let (_rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
        let close_lbl = tr(locale, "btn.cancel");
        let resp = paint_icon_button_named(ui, resp, "close", close_lbl, close_lbl, false);
        record_widget(ui, meta, &resp, "modal.close", "button", close_lbl, None, None, true, None, ZLayer::ModalDialog, false, None);
        if resp.clicked() {
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
    });

    ui.add_space(4.0);
    let prefix = tr(locale, "anova.resolved_prefix");
    let full_banner = format!("{prefix}: {banner}");
    let banner_frame = egui::Frame::NONE
        .fill(tokens.active_bg)
        .stroke(Stroke::new(1.0, tokens.accent))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 5));
    let banner_inner_w = (header_w - 16.0).max(120.0);
    banner_frame.show(ui, |ui| {
        ui.set_width(banner_inner_w);
        ui.set_max_width(banner_inner_w);
        let resp = render_clipped_text(
            ui,
            meta,
            ClippedTextSpec {
                widget_id: "edit.resolved_test_banner",
                role: "status",
                text: &full_banner,
                font_size: 12.0,
                color: tokens.text_strong,
                z_layer: ZLayer::ModalDialog,
                tooltip: None,
                record_meta: true,
            },
        );
        let _ = resp;
    });
}

fn render_modal_tab_strip(
    ui: &mut Ui,
    locale: &str,
    tokens: &Tokens,
    ep: &EditAnalysisParametersState,
    state: &mut AnovaModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let count = AnovaModalTab::ALL.len() as f32;
    let gap = 4.0;
    let total_w = ui.available_width().clamp_or_lo(220.0, 736.0);
    let each_w = ((total_w - gap * (count - 1.0)) / count).max(40.0);
    let tab_h = 26.0;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (idx, &tab) in AnovaModalTab::ALL.iter().enumerate() {
            let enablement = tab_enablement(ep, tab);
            let full_label = tab_label(locale, tab).to_owned();
            let selected = state.active_tab == tab;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(each_w, tab_h), if enablement.enabled { Sense::click() } else { Sense::hover() });

            let bg = if !enablement.enabled {
                tokens.panel_bg
            } else if selected {
                tokens.active_bg
            } else if resp.hovered() {
                tokens.hover_bg
            } else {
                tokens.button_bg
            };
            let border = if !enablement.enabled {
                tokens.divider
            } else if selected {
                tokens.accent
            } else {
                tokens.button_border
            };
            let fg = if !enablement.enabled {
                tokens.text_disabled
            } else if selected {
                tokens.text_strong
            } else {
                tokens.text_primary
            };

            ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
            ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, border), StrokeKind::Inside);

            let display_prefix = if enablement.enabled { "" } else { "🔒 " };
            let text_max_w = (rect.width() - 8.0).max(16.0);
            let tab_text = format!("{display_prefix}{full_label}");
            let (galley, ellipsized) = super::ui_kit::elided_galley(ui.painter(), &tab_text, FontId::proportional(11.5), fg, text_max_w, false);
            let text_pos = Pos2::new(rect.center().x - (galley.size().x * 0.5).min(text_max_w * 0.5), rect.center().y - galley.size().y * 0.5);
            ui.painter().with_clip_rect(rect.shrink(3.0)).galley(text_pos, galley, fg);

            let a11y_name = full_label.clone();
            let tab_enabled = enablement.enabled;
            resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Tab, tab_enabled, selected, a11y_name.clone()));

            let tip = if let Some(reason) = enablement.disabled_reason.as_ref() {
                format!("{full_label}: {reason}")
            } else if ellipsized {
                full_label.clone()
            } else {
                String::new()
            };
            let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };

            if enablement.enabled && resp.has_focus() {
                if ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                    step_enabled_tab(ep, state, 1, intents);
                } else if ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
                    step_enabled_tab(ep, state, -1, intents);
                } else {
                    let _ = idx;
                }
            }

            if enablement.enabled && resp.clicked() {
                state.active_tab = tab;
                intents.push(UiIntent::SetEditParamsActiveTab { tab: tab.legacy_id().to_owned() });
            }

            let wid = format!("edit.tab.{}", tab.legacy_id());
            record_widget(
                ui,
                meta,
                &resp,
                &wid,
                "tab",
                &full_label,
                None,
                Some(json!(selected)),
                enablement.enabled,
                enablement.disabled_reason.as_deref(),
                ZLayer::ModalDialog,
                ellipsized,
                ellipsized.then_some(full_label.as_str()),
            );
        }
    });
}

struct TabRenderCtx<'a> {
    app: &'a UiApp,
    ep: &'a EditAnalysisParametersState,
    anova: &'a OneWayAnovaSpec,
    doc: &'a ProjectDocument,
    result_sheet_id: &'a SheetId,
    locale: &'a str,
    tokens: &'a Tokens,
    spec_p_fmt: PValueFormat,
    conf_pct: f64,
}

fn render_tab_contents(
    ui: &mut Ui,
    rc: TabRenderCtx<'_>,
    state: &mut AnovaModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    match state.active_tab {
        AnovaModalTab::ExperimentalDesign => render_tab_experimental_design(ui, rc, meta, intents),
        AnovaModalTab::AssumptionsAndTest => render_tab_repeated_measures(ui, rc, meta, intents),
        AnovaModalTab::MultipleComparisons => render_tab_multiple_comparisons(ui, rc, state, meta, intents),
        AnovaModalTab::Options => render_tab_options(ui, rc, state, meta, intents),
        AnovaModalTab::ResidualsAndPlots => render_tab_residuals(ui, rc, meta, intents),
    }
}

fn render_tab_experimental_design(ui: &mut Ui, rc: TabRenderCtx<'_>, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let reml_active = is_reml_mixed_effects_active(rc.ep, rc.doc);
    let src_id = rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
    let assume_en = r2_assume_gaussian_allowed(rc.doc, src_id);
    let paired_en = r1_paired_or_matched_allowed(rc.doc, src_id);

    let wide = ui.available_width() >= 500.0;
    if wide {
        let total_w = ui.available_width();
        let left_w = (total_w * 0.56).max(200.0);
        let right_w = (total_w - left_w - 8.0).max(150.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(left_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(left_w);
                ui.set_max_width(left_w);
                render_design_controls_left(ui, &rc, &assume_en, &paired_en, reml_active, meta, intents);
            });
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(Vec2::new(right_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(right_w);
                ui.set_max_width(right_w);
                render_design_right_pane(ui, &rc, reml_active, meta, intents);
            });
        });
    } else {
        render_design_controls_left(ui, &rc, &assume_en, &paired_en, reml_active, meta, intents);
        ui.add_space(8.0);
        render_design_right_pane(ui, &rc, reml_active, meta, intents);
    }
}

fn render_design_controls_left(
    ui: &mut Ui,
    rc: &TabRenderCtx<'_>,
    assume_en: &ControlEnablement,
    paired_en: &ControlEnablement,
    reml_active: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    render_section_title(ui, rc.tokens, tr(rc.locale, "stat_params.section.datasets"));
    let gauss_lbl = tr(rc.locale, "stat_params.label.assume_gaussian");
    if render_modal_checkbox(ui, rc.tokens, meta, "edit.assume_gaussian", gauss_lbl, rc.ep.assume_gaussian, assume_en) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.assume_gaussian") });
    }

    let paired_lbl = tr(rc.locale, "stat_params.label.paired_matched");
    if render_modal_checkbox(ui, rc.tokens, meta, "edit.paired_or_matched", paired_lbl, rc.ep.paired_or_matched, paired_en) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.paired_or_matched") });
    }

    let is_lognormal =
        matches!(rc.anova.method, OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelchBf | OneWayMethod::LognormalRepeatedMeasures { .. });
    let src_id = rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
    let lognormal_en = r2_one_way_lognormal_allowed(rc.ep.assume_gaussian, rc.doc, src_id);
    let lognormal_lbl = tr(rc.locale, "anova.lognormal_toggle");
    if render_modal_checkbox(ui, rc.tokens, meta, "edit.anova.lognormal", lognormal_lbl, is_lognormal, &lognormal_en) {
        let next_method = match (rc.anova.method, !is_lognormal) {
            (OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf, true) => "lognormal_welch",
            (OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf, false) => "welch",
            (OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }, true) => "lognormal_rm",
            (OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }, false) => "rm",
            (_, true) => "lognormal_ordinary",
            (_, false) => "ordinary",
        };
        intents.push(UiIntent::StatParams(super::StatParamsIntent::SetOneWayMethod { method: String::from(next_method) }));
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if render_modal_seg_btn(
            ui,
            rc.tokens,
            meta,
            "edit.anova.ordinary",
            "Ordinary",
            matches!(rc.anova.method, OneWayMethod::OrdinaryAnova | OneWayMethod::LognormalOrdinary),
            &ControlEnablement::enabled(),
        ) {
            let slug = if is_lognormal { "lognormal_ordinary" } else { "ordinary" };
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetOneWayMethod { method: String::from(slug) }));
        }
        if render_modal_seg_btn(
            ui,
            rc.tokens,
            meta,
            "edit.anova.welch",
            "Welch",
            matches!(rc.anova.method, OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf),
            &ControlEnablement::enabled(),
        ) {
            let slug = if is_lognormal { "lognormal_welch" } else { "welch" };
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetOneWayMethod { method: String::from(slug) }));
        }
        if render_modal_seg_btn(
            ui,
            rc.tokens,
            meta,
            "edit.anova.rm",
            "RM ANOVA",
            matches!(rc.anova.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }),
            paired_en,
        ) {
            let slug = if is_lognormal { "lognormal_rm" } else { "rm" };
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetOneWayMethod { method: String::from(slug) }));
        }
        if render_modal_seg_btn(
            ui,
            rc.tokens,
            meta,
            "edit.anova.kruskal",
            "Kruskal\u{2013}Wallis",
            rc.anova.method == OneWayMethod::KruskalWallis,
            assume_en,
        ) {
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetOneWayMethod { method: String::from("kruskal") }));
        }
        let friedman_en = if !assume_en.enabled { assume_en } else { paired_en };
        if render_modal_seg_btn(ui, rc.tokens, meta, "edit.anova.friedman", "Friedman", rc.anova.method == OneWayMethod::Friedman, friedman_en) {
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetOneWayMethod { method: String::from("friedman") }));
        }
    });

    ui.add_space(8.0);
    render_section_title(ui, rc.tokens, tr(rc.locale, "stat_params.tab.multiple_comparisons"));
    render_multiplicity_dropdown(ui, rc, reml_active, "anova_tab1_mult", meta, intents);

    let tukey_en = r1b_post_hoc_option_enabled(rc.ep.assume_gaussian, reml_active, MultiplicityMethod::TukeyHsd);
    if render_modal_radio_with_tooltip(
        ui,
        rc.tokens,
        meta,
        "edit.post_hoc.tukey",
        post_hoc_banner_name(rc.locale, MultiplicityMethod::TukeyHsd),
        rc.anova.multiplicity.method == MultiplicityMethod::TukeyHsd,
        &tukey_en,
        multiplicity_hover_help(rc.locale, MultiplicityMethod::TukeyHsd),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.post_hoc.tukey") });
    }

    let dunn_en = r1b_post_hoc_option_enabled(rc.ep.assume_gaussian, reml_active, MultiplicityMethod::DunnRankSum);
    if render_modal_radio_with_tooltip(
        ui,
        rc.tokens,
        meta,
        "edit.post_hoc.dunn",
        post_hoc_banner_name(rc.locale, MultiplicityMethod::DunnRankSum),
        rc.anova.multiplicity.method == MultiplicityMethod::DunnRankSum,
        &dunn_en,
        multiplicity_hover_help(rc.locale, MultiplicityMethod::DunnRankSum),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.post_hoc.dunn") });
    }

    render_alpha_stepper(ui, rc, meta, intents);
}

fn render_design_right_pane(ui: &mut Ui, rc: &TabRenderCtx<'_>, reml_active: bool, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    render_section_title(ui, rc.tokens, tr(rc.locale, "stat_params.section.schematic"));
    draw_experimental_design_schematic(ui, rc, reml_active, meta, intents);

    ui.add_space(8.0);
    let titles = column_titles_for_draft(rc.doc, rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()));
    let selected_sets = rc.ep.draft.as_ref().map_or(&[][..], |d| d.selected_data_sets.as_slice());
    let all_checked = selected_sets.is_empty();
    if render_modal_checkbox(ui, rc.tokens, meta, "edit.dataset.all", "All Data Sets / Columns", all_checked, &ControlEnablement::enabled()) {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::SelectAllDatasets));
    }
    for (idx, col_name) in titles.iter().enumerate() {
        let checked = selected_sets.is_empty() || selected_sets.contains(&idx);
        let wid = format!("edit.dataset.{idx}");
        if render_modal_checkbox(ui, rc.tokens, meta, &wid, col_name, checked, &ControlEnablement::enabled()) {
            intents.push(UiIntent::StatParams(super::StatParamsIntent::ToggleDataset { idx }));
        }
    }
}

fn draw_experimental_design_schematic(
    ui: &mut Ui,
    rc: &TabRenderCtx<'_>,
    reml_active: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let w = (ui.available_width() - 6.0).clamp_or_lo(140.0, 224.0);
    let h = 110.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let bg = rc.tokens.panel_bg;
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, rc.tokens.border), StrokeKind::Inside);

    let caption = if rc.ep.paired_or_matched && reml_active {
        tr(rc.locale, "anova.schematic.reml")
    } else if rc.ep.paired_or_matched {
        tr(rc.locale, "anova.schematic.paired")
    } else {
        tr(rc.locale, "anova.schematic.independent")
    };
    let (cap_galley, _) = super::ui_kit::elided_galley(
        ui.painter(),
        caption,
        FontId::proportional(rc.tokens.metrics.font_ui_small_pt),
        rc.tokens.text_muted,
        (rect.width() - 16.0).max(40.0),
        false,
    );
    ui.painter().with_clip_rect(rect.shrink(4.0)).galley(Pos2::new(rect.left() + 8.0, rect.top() + 5.0), cap_galley, rc.tokens.text_muted);

    let plot = Rect::from_min_max(Pos2::new(rect.left() + 14.0, rect.top() + 26.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 10.0));
    let cols_x = [plot.left() + plot.width() * 0.18, plot.center().x, plot.right() - plot.width() * 0.18];
    let palette = [rc.tokens.accent, rc.tokens.role_fx, rc.tokens.role_cat];
    let subject_offsets = [[0.22_f32, 0.35, 0.25], [0.52, 0.48, 0.62], [0.80, 0.72, 0.85]];

    if rc.ep.paired_or_matched {
        for (s_idx, offsets) in subject_offsets.iter().enumerate() {
            let pts: [Pos2; 3] = [
                Pos2::new(cols_x[0], plot.top() + plot.height() * offsets[0]),
                Pos2::new(cols_x[1], plot.top() + plot.height() * offsets[1]),
                Pos2::new(cols_x[2], plot.top() + plot.height() * offsets[2]),
            ];
            let line_col = if reml_active && s_idx == 1 { rc.tokens.link_red } else { rc.tokens.accent };
            ui.painter().line_segment([pts[0], pts[1]], Stroke::new(1.5, line_col));
            if !(reml_active && s_idx == 1) {
                ui.painter().line_segment([pts[1], pts[2]], Stroke::new(1.5, line_col));
            }
            for (c_idx, pt) in pts.iter().enumerate() {
                if reml_active && s_idx == 1 && c_idx == 2 {
                    ui.painter().circle_stroke(*pt, 4.0, Stroke::new(1.4, rc.tokens.link_red));
                } else {
                    ui.painter().circle_filled(*pt, 4.0, palette[c_idx]);
                }
            }
        }
    } else {
        for (c_idx, cx) in cols_x.iter().enumerate() {
            let col = palette[c_idx];
            let mean_y = plot.top() + plot.height() * (0.45 + 0.08 * (c_idx as f32 - 1.0));
            ui.painter().line_segment([Pos2::new(cx - 14.0, mean_y), Pos2::new(cx + 14.0, mean_y)], Stroke::new(2.0, col));
            for (d_idx, dy) in [-14.0_f32, -4.0, 6.0, 14.0].iter().enumerate() {
                let dx = ((d_idx as f32) - 1.5) * 4.5;
                ui.painter().circle_filled(Pos2::new(cx + dx, mean_y + *dy), 3.3, col);
            }
        }
    }

    let name = caption.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    let resp = resp.on_hover_text(caption);
    record_widget(
        ui,
        meta,
        &resp,
        "edit.design.schematic",
        "button",
        caption,
        None,
        Some(json!(caption)),
        true,
        None,
        ZLayer::ModalDialog,
        false,
        None,
    );
    if resp.clicked() {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::ToggleSchematic));
    }
}

fn render_tab_repeated_measures(ui: &mut Ui, rc: TabRenderCtx<'_>, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let reml_active = is_reml_mixed_effects_active(rc.ep, rc.doc);
    let sph_en = r1b_sphericity_correction(rc.ep.paired_or_matched, reml_active);
    let reml_en = r1_sphericity_or_reml_control(rc.ep.paired_or_matched);
    let gg_checked = !matches!(
        rc.anova.method,
        OneWayMethod::RepeatedMeasures { geisser_greenhouse: false } | OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false }
    );

    render_section_title(ui, rc.tokens, "Repeated-Measures Sphericity & Mixed-Effects REML");
    if render_modal_checkbox(
        ui,
        rc.tokens,
        meta,
        "edit.sphericity.geisser_greenhouse",
        "Apply Geisser\u{2013}Greenhouse sphericity correction (epsilon)",
        gg_checked,
        &sph_en,
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.sphericity.geisser_greenhouse") });
    }
    if render_modal_radio(ui, rc.tokens, meta, "edit.rm.assume_sphericity", "Assume sphericity (unadjusted df)", !gg_checked && !reml_active, &sph_en)
        && gg_checked
    {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::ToggleGeisserGreenhouse));
    }
    if render_modal_checkbox(
        ui,
        rc.tokens,
        meta,
        "edit.rm.mixed_effects_reml",
        tr(rc.locale, "stat_params.rm.mixed_effects_reml"),
        rc.anova.mixed_effects_reml,
        &reml_en,
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.rm.mixed_effects_reml") });
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if render_modal_seg_btn(
            ui,
            rc.tokens,
            meta,
            "edit.rm.df_kenward_roger",
            tr(rc.locale, "stat_params.rm.df_kenward_roger"),
            rc.anova.df_method == MixedModelDfMethod::KenwardRoger,
            &reml_en,
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.rm.df_kenward_roger") });
        }
        if render_modal_seg_btn(
            ui,
            rc.tokens,
            meta,
            "edit.rm.df_satterthwaite",
            tr(rc.locale, "stat_params.rm.df_satterthwaite"),
            rc.anova.df_method == MixedModelDfMethod::Satterthwaite,
            &reml_en,
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.rm.df_satterthwaite") });
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if render_modal_seg_btn(
            ui,
            rc.tokens,
            meta,
            "edit.reml.cov.cs",
            tr(rc.locale, "reml.covariance.compound_symmetry"),
            rc.anova.residual_covariance == ResidualCovariance::CompoundSymmetry,
            &reml_en,
        ) {
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetResidualCovariance { cov: String::from("compound_symmetry") }));
        }
        if render_modal_seg_btn(
            ui,
            rc.tokens,
            meta,
            "edit.reml.cov.un",
            tr(rc.locale, "reml.covariance.unstructured"),
            rc.anova.residual_covariance == ResidualCovariance::Unstructured,
            &reml_en,
        ) {
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetResidualCovariance { cov: String::from("unstructured") }));
        }
    });

    ui.add_space(6.0);
    let (rows, cols, _) = source_table_shape(rc.doc, Some(rc.result_sheet_id));
    let info = if reml_active {
        format!(
            "Mixed-Effects REML active ({:?}): {rows} rows x {cols} groups (classical sphericity & Tukey/Dunnett/Games\u{2013}Howell disabled)",
            rc.anova.df_method
        )
    } else {
        format!("Subject blocks: {rows} matched rows across {cols} conditions")
    };
    render_clipped_text(
        ui,
        meta,
        ClippedTextSpec {
            widget_id: "edit.rm.block_info",
            role: "label",
            text: &info,
            font_size: 11.5,
            color: rc.tokens.text_muted,
            z_layer: ZLayer::ModalDialog,
            tooltip: None,
            record_meta: true,
        },
    );
}

fn render_tab_multiple_comparisons(
    ui: &mut Ui,
    rc: TabRenderCtx<'_>,
    state: &mut AnovaModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let reml_active = is_reml_mixed_effects_active(rc.ep, rc.doc);
    let mult = &rc.anova.multiplicity;
    let gate = |m: MultiplicityMethod| r1b_post_hoc_option_enabled(rc.ep.assume_gaussian, reml_active, m);

    render_section_title(ui, rc.tokens, tr(rc.locale, "stat_params.tab.multiple_comparisons"));
    render_multiplicity_dropdown(ui, &rc, reml_active, "anova_tab3_mult", meta, intents);

    if render_modal_radio_with_tooltip(
        ui,
        rc.tokens,
        meta,
        "edit.post_hoc.tukey",
        post_hoc_banner_name(rc.locale, MultiplicityMethod::TukeyHsd),
        mult.method == MultiplicityMethod::TukeyHsd,
        &gate(MultiplicityMethod::TukeyHsd),
        multiplicity_hover_help(rc.locale, MultiplicityMethod::TukeyHsd),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.post_hoc.tukey") });
    }
    let dunnett_method = MultiplicityMethod::Dunnett { control_column: rc.ep.control_column };
    if render_modal_radio_with_tooltip(
        ui,
        rc.tokens,
        meta,
        "edit.post_hoc.dunnett",
        post_hoc_banner_name(rc.locale, MultiplicityMethod::Dunnett { control_column: rc.ep.control_column }),
        matches!(mult.method, MultiplicityMethod::Dunnett { .. }),
        &gate(dunnett_method),
        multiplicity_hover_help(rc.locale, dunnett_method),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.post_hoc.dunnett") });
    }
    if render_modal_radio_with_tooltip(
        ui,
        rc.tokens,
        meta,
        "edit.post_hoc.dunn",
        post_hoc_banner_name(rc.locale, MultiplicityMethod::DunnRankSum),
        mult.method == MultiplicityMethod::DunnRankSum,
        &gate(MultiplicityMethod::DunnRankSum),
        multiplicity_hover_help(rc.locale, MultiplicityMethod::DunnRankSum),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.post_hoc.dunn") });
    }

    ui.add_space(4.0);
    let seg_methods: [(&str, &str, MultiplicityMethod); 14] = [
        ("edit.post_hoc.bonferroni", "bonferroni", MultiplicityMethod::Bonferroni),
        ("edit.post_hoc.holm_bonferroni", "holm_bonferroni", MultiplicityMethod::HolmBonferroni),
        ("edit.post_hoc.hochberg", "hochberg", MultiplicityMethod::Hochberg),
        ("edit.post_hoc.hommel", "hommel", MultiplicityMethod::Hommel),
        ("edit.post_hoc.sidak", "sidak", MultiplicityMethod::Sidak),
        ("edit.post_hoc.holm_sidak", "holm_sidak", MultiplicityMethod::HolmSidak),
        ("edit.post_hoc.duncan", "duncan", MultiplicityMethod::Duncan),
        ("edit.post_hoc.scheffe", "scheffe", MultiplicityMethod::Scheffe),
        ("edit.post_hoc.fisher_lsd", "fisher_lsd", MultiplicityMethod::FisherLsd),
        ("edit.post_hoc.games_howell", "games_howell", MultiplicityMethod::GamesHowell),
        ("edit.post_hoc.none", "none", MultiplicityMethod::None),
        ("edit.post_hoc.bh", "bh", MultiplicityMethod::BenjaminiHochbergFdr),
        ("edit.post_hoc.bky", "bky", MultiplicityMethod::TwoStageBkyFdr),
        ("edit.post_hoc.by", "by", MultiplicityMethod::BenjaminiYekutieliFdr),
    ];
    ui.horizontal_wrapped(|ui| {
        for (wid, slug, m) in seg_methods {
            let en = gate(m);
            let lbl = post_hoc_banner_name(rc.locale, m);
            if render_modal_seg_btn_with_tooltip(ui, rc.tokens, meta, wid, lbl, mult.method == m, &en, multiplicity_hover_help(rc.locale, m)) {
                intents.push(UiIntent::StatParams(super::StatParamsIntent::SetMultiplicityMethod { slug: slug.to_owned() }));
            }
        }
    });

    ui.add_space(6.0);
    let step = render_stepper_row(
        ui,
        rc.tokens,
        meta,
        StepperSpec {
            id_prefix: "edit.mult_threshold",
            label: "Familywise Alpha / FDR Q",
            value_text: &format!("{:.3}", mult.threshold),
            enablement: &ControlEnablement::enabled(),
        },
    );
    if step < 0 {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::StepMultiplicityThreshold { delta: -0.01 }));
    } else if step > 0 {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::StepMultiplicityThreshold { delta: 0.01 }));
    }

    let cmp_ctrl_en = gate(MultiplicityMethod::Dunnett { control_column: rc.ep.control_column });
    if render_modal_checkbox(
        ui,
        rc.tokens,
        meta,
        "edit.compare_against_control",
        "Compare all groups against a designated control column",
        rc.ep.compare_against_control,
        &cmp_ctrl_en,
    ) {
        let next_cmp = !rc.ep.compare_against_control;
        if next_cmp && rc.ep.assume_gaussian {
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetMultiplicityMethod { slug: String::from("dunnett") }));
        } else if !next_cmp {
            let fallback = if !rc.ep.assume_gaussian {
                "dunn"
            } else if gate(MultiplicityMethod::TukeyHsd).enabled {
                "tukey"
            } else {
                "bonferroni"
            };
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetMultiplicityMethod { slug: String::from(fallback) }));
        } else {
            intents.push(UiIntent::StatParams(super::StatParamsIntent::SetCompareAgainstControl { enabled: true }));
        }
    }

    let ctrl_en = r3_control_column_picker(rc.ep.compare_against_control, mult.method);
    let titles = column_titles_for_draft(rc.doc, rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()));
    let ctrl_name = titles.get(rc.ep.control_column).cloned().unwrap_or_else(|| format!("Col {}", rc.ep.control_column + 1));
    let ctrl_lbl = format!("Control Column: {ctrl_name} (col {})", rc.ep.control_column + 1);
    if render_modal_seg_btn(ui, rc.tokens, meta, "edit.control_column", &ctrl_lbl, ctrl_en.enabled, &ctrl_en) {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::CycleControlColumn));
    }

    let sel_pairs_active = mult.selected_pairs.is_some();
    let sel_pairs_en = if titles.len() >= 2 {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Selected-pairs comparisons require at least two columns.")
    };
    if render_modal_checkbox(
        ui,
        rc.tokens,
        meta,
        "edit.compare_selected_pairs",
        "Compare only selected pairs of columns",
        sel_pairs_active,
        &sel_pairs_en,
    ) {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::SetCompareSelectedPairs { enabled: !sel_pairs_active }));
    }
    if let Some(chosen) = mult.selected_pairs.as_deref() {
        let active_cols: Vec<usize> = match rc.ep.draft.as_ref().map(|d| d.selected_data_sets.as_slice()) {
            Some(sel) if !sel.is_empty() => sel.iter().copied().filter(|&i| i < titles.len()).collect(),
            _ => (0..titles.len()).collect(),
        };
        let total_pairs = active_cols.len().saturating_mul(active_cols.len().saturating_sub(1)) / 2;
        if total_pairs > 15 {
            ui.label(egui::RichText::new(format!("Selected {} of {total_pairs} column pairs:", chosen.len())).small().color(rc.tokens.text_muted));
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Filter pairs:").small().color(rc.tokens.text_muted));
                let edit_w = (ui.available_width() - if state.selected_pairs_filter.is_empty() { 4.0 } else { 56.0 }).max(96.0);
                let resp = ui.add_sized(
                    [edit_w, 22.0],
                    egui::TextEdit::singleline(&mut state.selected_pairs_filter)
                        .id_salt("edit.selected_pairs.filter")
                        .hint_text("Filter column names..."),
                );
                super::ui_kit::record_modal_input(ui, &resp, meta, "edit.selected_pairs.filter", "Filter pairs", &state.selected_pairs_filter, true);
                if !state.selected_pairs_filter.is_empty()
                    && render_modal_seg_btn(ui, rc.tokens, meta, "edit.selected_pairs.filter_clear", "Clear", false, &ControlEnablement::enabled())
                {
                    state.selected_pairs_filter.clear();
                    state.selected_pairs_cache = None;
                }
            });
        } else if !state.selected_pairs_filter.is_empty() {
            state.selected_pairs_filter.clear();
            state.selected_pairs_cache = None;
        }

        let needle = state.selected_pairs_filter.trim().to_lowercase();
        let filtered_pairs_active = total_pairs > 15 && !needle.is_empty();
        let pair_count = if filtered_pairs_active {
            let fp = titles_fingerprint(&titles, &active_cols);
            ensure_filtered_pairs_cache(state, &needle, &active_cols, &titles, fp).len()
        } else {
            total_pairs
        };

        const PAIRS_PER_ROW: usize = 2;
        const ROW_H: f32 = 26.0;
        let num_rows = pair_count.div_ceil(PAIRS_PER_ROW);
        let chosen_lookup: Option<std::collections::HashSet<(usize, usize)>> =
            (chosen.len() > 16).then(|| chosen.iter().map(|&(a, b)| (a.min(b), a.max(b))).collect());
        let is_pair_chosen = |col_a: usize, col_b: usize| -> bool {
            let key = (col_a.min(col_b), col_a.max(col_b));
            match &chosen_lookup {
                Some(set) => set.contains(&key),
                None => chosen.iter().any(|&(x, y)| (x == col_a && y == col_b) || (x == col_b && y == col_a)),
            }
        };

        if pair_count == 0 {
            ui.label(
                egui::RichText::new(if total_pairs == 0 {
                    "Need at least 2 selected data columns to form pairs."
                } else {
                    "No column pairs match the current filter."
                })
                .small()
                .color(rc.tokens.text_muted),
            );
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("edit_selected_pairs_scroll", active_cols.len()))
                .max_height(if total_pairs > 15 { 132.0 } else { 200.0 })
                .auto_shrink([false, true])
                .show_rows(ui, ROW_H, num_rows, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for row_idx in row_range {
                        let start = row_idx.saturating_mul(PAIRS_PER_ROW);
                        let end = (start + PAIRS_PER_ROW).min(pair_count);
                        ui.horizontal(|ui| {
                            let slot_w = ((ui.available_width() - 6.0) / PAIRS_PER_ROW as f32).max(80.0);
                            for idx in start..end {
                                let pair = if filtered_pairs_active {
                                    state.selected_pairs_cache.as_ref().and_then(|c| c.pairs.get(idx).copied())
                                } else {
                                    pair_positions_at(active_cols.len(), idx)
                                        .and_then(|(pos_a, pos_b)| Some((*active_cols.get(pos_a)?, *active_cols.get(pos_b)?)))
                                };
                                let Some((col_a, col_b)) = pair else {
                                    continue;
                                };
                                let is_chosen = is_pair_chosen(col_a, col_b);
                                let lbl_a = titles.get(col_a).map_or("Col", String::as_str);
                                let lbl_b = titles.get(col_b).map_or("Col", String::as_str);
                                let chip_lbl = format!("{lbl_a} vs. {lbl_b}");
                                let wid = format!("edit.selected_pair.{col_a}.{col_b}");
                                ui.allocate_ui_with_layout(egui::vec2(slot_w, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    if render_modal_seg_btn(ui, rc.tokens, meta, &wid, &chip_lbl, is_chosen, &ControlEnablement::enabled()) {
                                        intents.push(UiIntent::StatParams(super::StatParamsIntent::ToggleSelectedPair { a: col_a, b: col_b }));
                                    }
                                });
                            }
                        });
                    }
                });
        }
    }

    if render_modal_checkbox(
        ui,
        rc.tokens,
        meta,
        "edit.mult_report_ci",
        "Compute confidence intervals for pairwise differences",
        mult.report_confidence_intervals,
        &ControlEnablement::enabled(),
    ) {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::ToggleMultiplicityReportCi));
    }

    ui.add_space(4.0);
    render_section_title(ui, rc.tokens, tr(rc.locale, "stat_params.section.cld_compat"));
    let cld_msg = cld_status_message(mult.method);
    render_clipped_text(
        ui,
        meta,
        ClippedTextSpec {
            widget_id: "edit.mc.cld_status",
            role: "label",
            text: cld_msg,
            font_size: 11.5,
            color: rc.tokens.text_muted,
            z_layer: ZLayer::ModalDialog,
            tooltip: None,
            record_meta: true,
        },
    );
}

fn render_tab_options(
    ui: &mut Ui,
    rc: TabRenderCtx<'_>,
    state: &mut AnovaModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    render_section_title(ui, rc.tokens, "Significance Level & Confidence Intervals");
    render_alpha_stepper(ui, &rc, meta, intents);

    ui.horizontal_wrapped(|ui| {
        for (wid, pct, lbl) in
            [("edit.conf.90", 90.0_f64, "90% CI (α=0.10)"), ("edit.conf.95", 95.0, "95% CI (α=0.05)"), ("edit.conf.99", 99.0, "99% CI (α=0.01)")]
        {
            if render_modal_seg_btn(ui, rc.tokens, meta, wid, lbl, (rc.conf_pct - pct).abs() < 0.05, &ControlEnablement::enabled()) {
                state.confidence_percent_draft = pct;
                if let Ok(level) = curvebook_doc::ConfidenceLevel::from_percent(pct) {
                    intents.push(UiIntent::SetEditParamsConfidence { level });
                }
            }
        }
    });

    ui.add_space(6.0);
    render_section_title(ui, rc.tokens, "ANOVA Options");
    if render_modal_checkbox(
        ui,
        rc.tokens,
        meta,
        "edit.compute_effect_sizes",
        "Compute effect sizes (eta-squared / omega-squared)",
        rc.anova.compute_effect_sizes,
        &ControlEnablement::enabled(),
    ) {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::ToggleEffectSizes));
    }

    let gg_checked = !matches!(
        rc.anova.method,
        OneWayMethod::RepeatedMeasures { geisser_greenhouse: false } | OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false }
    );
    let reml_active = is_reml_mixed_effects_active(rc.ep, rc.doc);
    let sph_en = r1b_sphericity_correction(rc.ep.paired_or_matched, reml_active);
    if render_modal_checkbox(
        ui,
        rc.tokens,
        meta,
        "edit.sphericity.geisser_greenhouse",
        "Geisser\u{2013}Greenhouse sphericity correction",
        gg_checked,
        &sph_en,
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.sphericity.geisser_greenhouse") });
    }

    ui.add_space(6.0);
    render_section_title(ui, rc.tokens, "P-Value Display Formatting");
    ui.horizontal_wrapped(|ui| {
        for (wid, slug, lbl, active) in [
            ("edit.pval.four_decimal", "four_decimal", "0.0001", matches!(rc.spec_p_fmt, PValueFormat::FourDecimal)),
            ("edit.pval.apa", "apa", "APA", matches!(rc.spec_p_fmt, PValueFormat::Apa)),
            ("edit.pval.nejm", "nejm", "NEJM", matches!(rc.spec_p_fmt, PValueFormat::Nejm)),
            ("edit.pval.custom", "custom", "Custom", matches!(rc.spec_p_fmt, PValueFormat::Custom { .. })),
        ] {
            if render_modal_seg_btn(ui, rc.tokens, meta, wid, lbl, active, &ControlEnablement::enabled()) {
                intents.push(UiIntent::StatParams(super::StatParamsIntent::SetPValueFormat { slug: slug.to_owned() }));
            }
        }
    });

    let digits = match rc.spec_p_fmt {
        PValueFormat::FourDecimal => 4,
        PValueFormat::Apa | PValueFormat::Nejm => 3,
        PValueFormat::Custom { decimals, .. } => decimals,
    };
    let r9_en = r9_pvalue_precision_spinner(&rc.spec_p_fmt);
    let step = render_stepper_row(
        ui,
        rc.tokens,
        meta,
        StepperSpec { id_prefix: "edit.pvalue.digits", label: "Custom P-Value Decimal Digits", value_text: &digits.to_string(), enablement: &r9_en },
    );
    if step < 0 {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::StepPValueDigits { delta: -1 }));
    } else if step > 0 {
        intents.push(UiIntent::StatParams(super::StatParamsIntent::StepPValueDigits { delta: 1 }));
    }
}

fn render_tab_residuals(ui: &mut Ui, rc: TabRenderCtx<'_>, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let st = &rc.app.canvas_dialogs.edit_params;
    render_section_title(ui, rc.tokens, "Residual, Q-Q & Assumption Diagnostics");
    ui.label(
        egui::RichText::new("Client preview toggles: ResultSheet diagnostics tabs are generated automatically by the engine.")
            .small()
            .color(rc.tokens.text_muted),
    );
    ui.add_space(4.0);

    for (wid, flag, lbl, checked) in [
        ("edit.diag.qq_plot", super::DiagToggleFlag::QqPlot, tr(rc.locale, "stat_params.label.qq_diagnostics"), st.diag_qq_plot),
        ("edit.diag.residuals_table", super::DiagToggleFlag::Residuals, tr(rc.locale, "stat_params.label.residuals_table"), st.diag_residuals_plot),
        (
            "edit.diag.homoscedasticity",
            super::DiagToggleFlag::Homoscedasticity,
            "Test homogeneity of variances (Brown\u{2013}Forsythe / Bartlett)",
            st.diag_homoscedasticity,
        ),
        (
            "edit.diag.assumption_checklist",
            super::DiagToggleFlag::Checklist,
            "Generate plain-language assumption diagnostic checklist",
            st.diag_assumption_checklist,
        ),
        ("edit.diag.influence_leverage", super::DiagToggleFlag::Influence, "Leverage & influence diagnostics", st.diag_influence_leverage),
    ] {
        if render_modal_checkbox(ui, rc.tokens, meta, wid, lbl, checked, &ControlEnablement::enabled()) {
            intents.push(UiIntent::StatParams(super::StatParamsIntent::ToggleDiag { flag }));
        }
    }

    ui.add_space(6.0);
    draw_residual_qq_schematic(ui, &rc, meta);

    ui.add_space(6.0);
    render_clipped_text(
        ui,
        meta,
        ClippedTextSpec {
            widget_id: "edit.diag.tabs_preview",
            role: "label",
            text: "Expected output tabs: Main ANOVA, Multiple Comparisons, Homogeneity / Sphericity, Diagnostics",
            font_size: 11.5,
            color: rc.tokens.text_muted,
            z_layer: ZLayer::ModalDialog,
            tooltip: None,
            record_meta: true,
        },
    );
}

fn draw_residual_qq_schematic(ui: &mut Ui, rc: &TabRenderCtx<'_>, meta: &mut FrameInspectMeta) {
    let w = ui.available_width().clamp_or_lo(140.0, 340.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 72.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(6), rc.tokens.panel_bg);
    ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, rc.tokens.border), StrokeKind::Inside);

    let title = if rc.ep.assume_gaussian { "Normal Q-Q & Homoscedasticity Preview" } else { "Rank / Kruskal-Friedman Distribution Preview" };
    ui.painter().with_clip_rect(rect.shrink(4.0)).text(
        Pos2::new(rect.left() + 8.0, rect.top() + 5.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(rc.tokens.metrics.font_ui_small_pt),
        rc.tokens.text_muted,
    );

    let plot = Rect::from_min_max(Pos2::new(rect.left() + 14.0, rect.top() + 22.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 8.0));
    ui.painter().line_segment([plot.left_bottom(), plot.right_top()], Stroke::new(1.2, rc.tokens.accent));
    for (idx, frac) in [0.15_f32, 0.30, 0.45, 0.60, 0.75, 0.90].iter().enumerate() {
        let px = plot.left() + plot.width() * *frac;
        let jitter = if idx % 2 == 0 { -2.5 } else { 2.5 };
        let py = plot.bottom() - plot.height() * *frac + jitter;
        ui.painter().circle_filled(Pos2::new(px, py.clamp_or_lo(plot.top() + 3.0, plot.bottom() - 3.0)), 2.8, rc.tokens.accent);
    }
    let ak_title = title.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Image, true, ak_title.clone()));
    record_widget(ui, meta, &resp, "edit.diag.schematic", "image", title, None, None, true, None, ZLayer::ModalDialog, false, None);
}

fn render_method_reference_card(
    ui: &mut Ui,
    locale: &str,
    tokens: &Tokens,
    state: &mut AnovaModalEguiState,
    anova: &OneWayAnovaSpec,
    meta: &mut FrameInspectMeta,
) {
    let card_frame = egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(8));
    card_frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            let ref_hdr = tr(locale, "anova.method_ref");
            render_clipped_text(
                ui,
                meta,
                ClippedTextSpec {
                    widget_id: "edit.method_ref.title",
                    role: "label",
                    text: ref_hdr,
                    font_size: 12.0,
                    color: tokens.text_strong,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: None,
                    record_meta: false,
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").clicked() {
                    state.show_method_reference = false;
                }
            });
        });
        let summary = match anova.method {
            OneWayMethod::OrdinaryAnova => "Ordinary ANOVA partitions total SS = SS_between + SS_within under Gaussian equal-variance assumptions.",
            OneWayMethod::BrownForsytheAndWelch => "Welch / Brown\u{2013}Forsythe ANOVA adjusts denominator df for unequal group variances without pooling SD.",
            OneWayMethod::RepeatedMeasures { .. } => {
                "Repeated-Measures ANOVA removes between-subject variability; Geisser\u{2013}Greenhouse corrects for sphericity violations, or REML fits incomplete blocks."
            }
            OneWayMethod::KruskalWallis => "Kruskal\u{2013}Wallis compares rank sums across independent columns; pair with Dunn's test + Bonferroni/\u{0160}\u{00ed}d\u{00e1}k multiplicity.",
            OneWayMethod::Friedman => "Friedman's test ranks observations within matched subject rows across >= 2 treatments.",
            OneWayMethod::LognormalOrdinary => "Lognormal ordinary ANOVA analyzes natural-log-transformed positive data and back-transforms geometric mean ratios.",
            OneWayMethod::LognormalWelchBf => "Lognormal Welch / Brown\u{2013}Forsythe ANOVA compares natural-log-transformed positive groups without assuming equal log-scale variances.",
            OneWayMethod::LognormalRepeatedMeasures { .. } => {
                "Lognormal repeated-measures ANOVA analyzes natural-log-transformed positive matched subjects and back-transforms geometric mean ratios."
            }
        };
        render_clipped_text(
            ui,
            meta,
            ClippedTextSpec {
                widget_id: "edit.method_ref.body",
                role: "label",
                text: summary,
                font_size: tokens.metrics.font_ui_small_pt,
                color: tokens.text_primary,
                z_layer: ZLayer::ModalDialog,
                tooltip: None,
                record_meta: false,
            },
        );
    });
}

struct ModalFooterCtx<'a> {
    locale: &'a str,
    tokens: &'a Tokens,
    spec: &'a AnalysisSpec,
    apply_enabled: bool,
}

pub(super) struct FooterBtnSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) primary: bool,
    pub(super) selected: bool,
    pub(super) enabled: bool,
}

fn render_modal_footer(
    ui: &mut Ui,
    fc: ModalFooterCtx<'_>,
    state: &mut AnovaModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    ui.separator();
    ui.add_space(4.0);
    let is_create_mode = !fc.apply_enabled;
    let primary_label = if is_create_mode { tr(fc.locale, "anova.run_analysis") } else { tr(fc.locale, "anova.update_analysis") };
    let method_ref_label = tr(fc.locale, "anova.method_ref");
    let save_default_label = if state.method_saved_as_default { tr(fc.locale, "anova.saved_default") } else { tr(fc.locale, "anova.save_default") };
    let cancel_label = tr(fc.locale, "btn.cancel");

    let compact = ui.available_width() < 640.0;
    if compact {
        ui.horizontal_wrapped(|ui| {
            if render_footer_button(
                ui,
                fc.tokens,
                meta,
                FooterBtnSpec {
                    widget_id: "dialog.button.method_ref",
                    label: method_ref_label,
                    primary: false,
                    selected: state.show_method_reference,
                    enabled: true,
                },
            ) {
                state.show_method_reference = !state.show_method_reference;
            }
            if render_footer_button(
                ui,
                fc.tokens,
                meta,
                FooterBtnSpec {
                    widget_id: "dialog.button.save_default",
                    label: save_default_label,
                    primary: false,
                    selected: state.method_saved_as_default,
                    enabled: true,
                },
            ) {
                state.saved_default_spec = Some(fc.spec.clone());
                state.method_saved_as_default = true;
                intents.push(UiIntent::SaveEditParamsAsDefault);
            }
            if render_footer_button(
                ui,
                fc.tokens,
                meta,
                FooterBtnSpec { widget_id: "modal.cancel", label: cancel_label, primary: false, selected: false, enabled: true },
            ) {
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            }
            if fc.apply_enabled
                && render_footer_button(
                    ui,
                    fc.tokens,
                    meta,
                    FooterBtnSpec { widget_id: "modal.apply", label: tr(fc.locale, "btn.apply"), primary: false, selected: false, enabled: true },
                )
            {
                intents.push(UiIntent::DialogButtonAction { action: String::from("apply") });
            }
            if render_footer_button(
                ui,
                fc.tokens,
                meta,
                FooterBtnSpec { widget_id: "modal.ok", label: primary_label, primary: true, selected: false, enabled: true },
            ) {
                intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
            }
        });
    } else {
        ui.horizontal(|ui| {
            if render_footer_button(
                ui,
                fc.tokens,
                meta,
                FooterBtnSpec {
                    widget_id: "dialog.button.method_ref",
                    label: method_ref_label,
                    primary: false,
                    selected: state.show_method_reference,
                    enabled: true,
                },
            ) {
                state.show_method_reference = !state.show_method_reference;
            }
            if render_footer_button(
                ui,
                fc.tokens,
                meta,
                FooterBtnSpec {
                    widget_id: "dialog.button.save_default",
                    label: save_default_label,
                    primary: false,
                    selected: state.method_saved_as_default,
                    enabled: true,
                },
            ) {
                state.saved_default_spec = Some(fc.spec.clone());
                state.method_saved_as_default = true;
                intents.push(UiIntent::SaveEditParamsAsDefault);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if render_footer_button(
                    ui,
                    fc.tokens,
                    meta,
                    FooterBtnSpec { widget_id: "modal.ok", label: primary_label, primary: true, selected: false, enabled: true },
                ) {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                }
                if fc.apply_enabled
                    && render_footer_button(
                        ui,
                        fc.tokens,
                        meta,
                        FooterBtnSpec { widget_id: "modal.apply", label: tr(fc.locale, "btn.apply"), primary: false, selected: false, enabled: true },
                    )
                {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("apply") });
                }
                if render_footer_button(
                    ui,
                    fc.tokens,
                    meta,
                    FooterBtnSpec { widget_id: "modal.cancel", label: cancel_label, primary: false, selected: false, enabled: true },
                ) {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
        });
    }
}

pub(super) fn render_footer_button(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: FooterBtnSpec<'_>) -> bool {
    let min_w: f32 = if spec.primary { 96.0 } else { 68.0 };
    let max_w = (ui.available_width() - 4.0).max(48.0);
    let (_, clicked) = crate::egui_shell::ui_kit::styled_button(
        ui,
        tokens,
        meta,
        crate::egui_shell::ui_kit::StyledButtonSpec {
            widget_id: spec.widget_id,
            role: "button",
            a11y_role: egui::Role::Button,
            a11y_selectable: false,
            label: spec.label,
            tooltip: None,
            command_id: None,
            width: crate::egui_shell::ui_kit::ButtonWidth::FitText { min_w, max_w, pad_x: 18.0 },
            height: 26.0,
            font_size: 12.0,
            radius: tokens.metrics.radius_md,
            text_align: crate::egui_shell::ui_kit::ButtonTextAlign::Center,
            break_anywhere: false,
            primary: spec.primary,
            selected: spec.selected,
            enabled: spec.enabled,
            accent_text_when_selected: false,
            border_override: None,
            value: None,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            skip_offscreen: false,
            clip_interact_to_viewport: false,
            tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::Standard,
        },
    );
    clicked
}

fn render_multiplicity_dropdown(
    ui: &mut Ui,
    rc: &TabRenderCtx<'_>,
    reml_active: bool,
    salt: &str,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let selected_text = post_hoc_banner_name(rc.locale, rc.anova.multiplicity.method);
    let options: [(&str, MultiplicityMethod); 17] = [
        ("tukey", MultiplicityMethod::TukeyHsd),
        ("dunnett", MultiplicityMethod::Dunnett { control_column: rc.ep.control_column }),
        ("dunn", MultiplicityMethod::DunnRankSum),
        ("bonferroni", MultiplicityMethod::Bonferroni),
        ("holm_bonferroni", MultiplicityMethod::HolmBonferroni),
        ("hochberg", MultiplicityMethod::Hochberg),
        ("hommel", MultiplicityMethod::Hommel),
        ("sidak", MultiplicityMethod::Sidak),
        ("holm_sidak", MultiplicityMethod::HolmSidak),
        ("duncan", MultiplicityMethod::Duncan),
        ("scheffe", MultiplicityMethod::Scheffe),
        ("fisher_lsd", MultiplicityMethod::FisherLsd),
        ("games_howell", MultiplicityMethod::GamesHowell),
        ("bh", MultiplicityMethod::BenjaminiHochbergFdr),
        ("bky", MultiplicityMethod::TwoStageBkyFdr),
        ("by", MultiplicityMethod::BenjaminiYekutieliFdr),
        ("none", MultiplicityMethod::None),
    ];

    let cb = dropdown(salt, selected_text).width((ui.available_width() - 8.0).clamp_or_lo(120.0, 260.0)).show_ui(ui, |ui| {
        for (slug, method) in options {
            let lbl = post_hoc_banner_name(rc.locale, method);
            let en = r1b_post_hoc_option_enabled(rc.ep.assume_gaussian, reml_active, method);
            let resp = ui.add_enabled(en.enabled, egui::Button::selectable(rc.anova.multiplicity.method == method, lbl));
            if !ui.clip_rect().intersects(resp.rect) {
                ui.ctx().accesskit_node_builder(resp.id, |node| node.set_hidden());
            }
            let tip = multiplicity_hover_help(rc.locale, method);
            let resp = if let Some(reason) = en.disabled_reason.as_deref() {
                resp.on_disabled_hover_text(format!("{tip}\n{reason}"))
            } else {
                resp.on_hover_text(tip)
            };
            if en.enabled && resp.clicked() {
                intents.push(UiIntent::StatParams(super::StatParamsIntent::SetMultiplicityMethod { slug: slug.to_owned() }));
            }
        }
    });
    if let Some(popup_resp) = &cb.popup_response {
        let popup_rect = popup_resp.rect;
        let clipped = if meta.viewport_rect.is_positive() { meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
        if clipped.is_positive() {
            popup_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Menu, true, "Multiplicity Method"));
            meta.record(FrameInspectNodeMeta {
                egui_id: popup_resp.id,
                accesskit_id: popup_resp.id.accesskit_id(),
                widget_id: format!("popup.{salt}"),
                role: String::from("listbox"),
                label: String::from("Multiplicity Method"),
                command_id: None,
                value: Some(json!(true)),
                enabled: true,
                disabled_reason: None,
                unclipped_rect: popup_rect,
                clipped_rect: clipped,
                z_layer: ZLayer::DropdownMenu,
                ellipsized: false,
                full_label: None,
                action_rank: None,
            });
        }
    }
    record_widget(
        ui,
        meta,
        &cb.response,
        "edit.multiplicity_method",
        "combobox",
        selected_text,
        None,
        Some(json!(selected_text)),
        true,
        None,
        ZLayer::ModalDialog,
        cb.ellipsized,
        cb.ellipsized.then_some(selected_text),
    );
}

fn render_alpha_stepper(ui: &mut Ui, rc: &TabRenderCtx<'_>, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let alpha = (1.0 - rc.conf_pct / 100.0).clamp_or_lo(0.001, 0.50);
    let alpha_label = tr(rc.locale, "stat_params.label.alpha");
    let step = render_stepper_row(
        ui,
        rc.tokens,
        meta,
        StepperSpec { id_prefix: "edit.alpha", label: alpha_label, value_text: &format!("{alpha:.3}"), enablement: &ControlEnablement::enabled() },
    );
    if step < 0 {
        let next_alpha = (alpha - 0.01).clamp_or_lo(0.005, 0.50);
        let next_conf = ((1.0 - next_alpha) * 100.0).clamp_or_lo(50.0, 99.5);
        if let Ok(level) = curvebook_doc::ConfidenceLevel::from_percent(next_conf) {
            intents.push(UiIntent::SetEditParamsConfidence { level });
        }
    } else if step > 0 {
        let next_alpha = (alpha + 0.01).clamp_or_lo(0.005, 0.50);
        let next_conf = ((1.0 - next_alpha) * 100.0).clamp_or_lo(50.0, 99.5);
        if let Ok(level) = curvebook_doc::ConfidenceLevel::from_percent(next_conf) {
            intents.push(UiIntent::SetEditParamsConfidence { level });
        }
    }
}

pub(super) struct StepperSpec<'a> {
    pub(super) id_prefix: &'a str,
    pub(super) label: &'a str,
    pub(super) value_text: &'a str,
    pub(super) enablement: &'a ControlEnablement,
}

pub(super) fn render_stepper_row(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: StepperSpec<'_>) -> i8 {
    let enabled = spec.enablement.enabled;
    let mut delta: i8 = 0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let text_col = if enabled { tokens.text_strong } else { tokens.text_disabled };
        let val_font = FontId::monospace(11.5);
        let natural_galley = ui.painter().layout_no_wrap(spec.value_text.to_owned(), val_font.clone(), text_col);
        let val_w = (natural_galley.size().x + 12.0).clamp_or_lo(42.0, 96.0);
        let controls_w = val_w + 72.0;
        let lbl_w = (ui.available_width() - controls_w).max(60.0);
        ui.allocate_ui(Vec2::new(lbl_w, 22.0), |ui| {
            render_clipped_text(
                ui,
                meta,
                ClippedTextSpec {
                    widget_id: &format!("{}.label", spec.id_prefix),
                    role: "label",
                    text: spec.label,
                    font_size: 12.0,
                    color: if enabled { tokens.text_primary } else { tokens.text_disabled },
                    z_layer: ZLayer::ModalDialog,
                    tooltip: spec.enablement.disabled_reason.as_deref(),
                    record_meta: false,
                },
            );
        });
        if render_modal_seg_btn(ui, tokens, meta, &format!("{}.dec", spec.id_prefix), "-", false, spec.enablement) {
            delta = -1;
        }
        let (val_rect, val_resp) = ui.allocate_exact_size(Vec2::new(val_w, 22.0), Sense::hover());
        ui.painter().rect_filled(val_rect, CornerRadius::same(tokens.metrics.radius_sm), tokens.input_bg);
        ui.painter().rect_stroke(val_rect, CornerRadius::same(tokens.metrics.radius_sm), Stroke::new(1.0, tokens.divider), StrokeKind::Inside);
        let (galley, ellipsized) = super::ui_kit::elided_galley(ui.painter(), spec.value_text, val_font, text_col, (val_w - 6.0).max(16.0), true);
        let text_pos = Pos2::new(val_rect.center().x - galley.size().x * 0.5, val_rect.center().y - galley.size().y * 0.5);
        ui.painter().with_clip_rect(val_rect.shrink(2.0)).galley(text_pos, galley, text_col);
        let val_name = format!("{}: {}", spec.label, spec.value_text);
        val_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, enabled, val_name.clone()));
        let val_resp = if let Some(reason) = spec.enablement.disabled_reason.as_deref() {
            val_resp.on_hover_text(reason)
        } else if ellipsized {
            val_resp.on_hover_text(spec.value_text)
        } else {
            val_resp
        };
        record_widget(
            ui,
            meta,
            &val_resp,
            &format!("{}.val", spec.id_prefix),
            "textbox",
            spec.label,
            None,
            Some(json!(spec.value_text)),
            enabled,
            spec.enablement.disabled_reason.as_deref(),
            ZLayer::ModalDialog,
            ellipsized,
            ellipsized.then_some(spec.value_text),
        );
        if render_modal_seg_btn(ui, tokens, meta, &format!("{}.inc", spec.id_prefix), "+", false, spec.enablement) {
            delta = 1;
        }
    });
    delta
}

pub(super) fn render_section_title(ui: &mut Ui, tokens: &Tokens, title: &str) {
    crate::egui_shell::ui_kit::plain_clipped_label(
        ui,
        title,
        ui.available_width().max(40.0),
        18.0,
        FontId::proportional(11.5),
        tokens.text_muted,
        false,
    );
}

pub(super) struct ClippedTextSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) role: &'a str,
    pub(super) text: &'a str,
    pub(super) font_size: f32,
    pub(super) color: Color32,
    pub(super) z_layer: ZLayer,
    pub(super) tooltip: Option<&'a str>,
    pub(super) record_meta: bool,
}

pub(super) fn render_clipped_text(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ClippedTextSpec<'_>) -> Response {
    crate::egui_shell::ui_kit::clipped_label(
        ui,
        meta,
        crate::egui_shell::ui_kit::ClippedLabelSpec {
            widget_id: spec.widget_id,
            role: spec.role,
            text: spec.text,
            max_w: ui.available_width().max(24.0),
            fixed_width: false,
            min_h: 18.0,
            font: FontId::proportional(spec.font_size),
            color: spec.color,
            z_layer: spec.z_layer,
            tooltip: spec.tooltip,
            record_meta: spec.record_meta,
            record_value: true,
            skip_offscreen: false,
        },
    )
    .unwrap_or_else(|| ui.allocate_exact_size(Vec2::ZERO, Sense::hover()).1)
}

/// Render a wrapping, selectable status/warning/error label with `FrameInspectMeta` registration
/// so users can highlight and copy modal diagnostics (`Cmd/Ctrl+C`).
pub(super) fn render_selectable_status_text(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ClippedTextSpec<'_>) -> Response {
    let mut resp = ui.add(egui::Label::new(egui::RichText::new(spec.text).size(spec.font_size).color(spec.color)).wrap().selectable(true));
    if let Some(tip) = spec.tooltip {
        resp = resp.on_hover_text(tip);
    }
    if spec.record_meta {
        record_widget(
            ui,
            meta,
            &resp,
            spec.widget_id,
            spec.role,
            spec.text,
            None,
            Some(json!(spec.text)),
            ui.is_enabled(),
            None,
            spec.z_layer,
            false,
            None,
        );
    }
    resp
}

pub(super) fn render_modal_checkbox(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    checked: bool,
    enablement: &ControlEnablement,
) -> bool {
    render_modal_choice_row(ui, tokens, meta, ModalChoiceSpec { widget_id, label, checked, is_radio: false, enablement, tooltip: None })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_modal_checkbox_with_tooltip(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    checked: bool,
    enablement: &ControlEnablement,
    tooltip: &str,
) -> bool {
    render_modal_choice_row(ui, tokens, meta, ModalChoiceSpec { widget_id, label, checked, is_radio: false, enablement, tooltip: Some(tooltip) })
}

pub(super) fn render_modal_radio(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    selected: bool,
    enablement: &ControlEnablement,
) -> bool {
    render_modal_choice_row(ui, tokens, meta, ModalChoiceSpec { widget_id, label, checked: selected, is_radio: true, enablement, tooltip: None })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_modal_radio_with_tooltip(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    selected: bool,
    enablement: &ControlEnablement,
    tooltip: &str,
) -> bool {
    render_modal_choice_row(
        ui,
        tokens,
        meta,
        ModalChoiceSpec { widget_id, label, checked: selected, is_radio: true, enablement, tooltip: Some(tooltip) },
    )
}

pub(super) struct ModalChoiceSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) checked: bool,
    pub(super) is_radio: bool,
    pub(super) enablement: &'a ControlEnablement,
    pub(super) tooltip: Option<&'a str>,
}

pub(super) fn render_modal_choice_row(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: ModalChoiceSpec<'_>) -> bool {
    crate::egui_shell::ui_kit::choice_row_with_tooltip(
        ui,
        tokens,
        meta,
        crate::egui_shell::ui_kit::ChoiceRowSpec {
            widget_id: spec.widget_id,
            label: spec.label,
            checked: spec.checked,
            is_radio: spec.is_radio,
            enabled: spec.enablement.enabled,
            disabled_reason: spec.enablement.disabled_reason.as_deref(),
            font_size: 12.0,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::ModalDialog,
            value: json!(spec.checked),
            tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::ModalAlwaysOpen,
        },
        spec.tooltip,
    )
}

pub(super) fn render_modal_seg_btn(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    selected: bool,
    enablement: &ControlEnablement,
) -> bool {
    render_modal_seg_btn_inner(ui, tokens, meta, widget_id, label, selected, enablement, None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_modal_seg_btn_with_tooltip(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    selected: bool,
    enablement: &ControlEnablement,
    tooltip: &str,
) -> bool {
    render_modal_seg_btn_inner(ui, tokens, meta, widget_id, label, selected, enablement, Some(tooltip))
}

#[allow(clippy::too_many_arguments)]
fn render_modal_seg_btn_inner(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    selected: bool,
    enablement: &ControlEnablement,
    tooltip: Option<&str>,
) -> bool {
    let max_w = (ui.available_width() - 2.0).max(32.0);
    let (_, clicked) = crate::egui_shell::ui_kit::styled_button(
        ui,
        tokens,
        meta,
        crate::egui_shell::ui_kit::StyledButtonSpec {
            widget_id,
            role: "button",
            a11y_role: egui::Role::Button,
            a11y_selectable: true,
            label,
            tooltip,
            command_id: None,
            width: crate::egui_shell::ui_kit::ButtonWidth::FitText { min_w: 24.0, max_w, pad_x: 14.0 },
            height: 22.0,
            font_size: 11.5,
            radius: tokens.metrics.radius_md,
            text_align: crate::egui_shell::ui_kit::ButtonTextAlign::Center,
            break_anywhere: false,
            primary: false,
            selected,
            enabled: enablement.enabled,
            accent_text_when_selected: false,
            border_override: None,
            value: Some(json!(selected)),
            disabled_reason: enablement.disabled_reason.as_deref(),
            z_layer: ZLayer::ModalDialog,
            skip_offscreen: true,
            clip_interact_to_viewport: false,
            tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::ModalAlwaysOpen,
        },
    );
    clicked
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_modal_textbox_row(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    widget_id: &str,
    label: &str,
    hint: &str,
    draft: &mut String,
    width: f32,
) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).color(tokens.text_primary));
        let te_id = Id::unique(widget_id);
        let resp = ui.add_sized(Vec2::new(width, 22.0), egui::TextEdit::singleline(draft).id(te_id).hint_text(hint));
        if resp.changed() {
            intents.push(UiIntent::SetTextFieldBuffer { widget_id: widget_id.into(), text: draft.clone() });
        }
        record_widget(ui, meta, &resp, widget_id, "textbox", label, None, Some(json!(draft.as_str())), true, None, ZLayer::ModalDialog, false, None);
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_widget(
    ui: &Ui,
    meta: &mut FrameInspectMeta,
    resp: &Response,
    widget_id: &str,
    role: &str,
    label: &str,
    command_id: Option<&str>,
    value: Option<serde_json::Value>,
    enabled: bool,
    disabled_reason: Option<&str>,
    z_layer: ZLayer,
    ellipsized: bool,
    full_label: Option<&str>,
) {
    crate::egui_shell::ui_kit::record_visible_viewport(
        ui,
        meta,
        resp,
        FrameInspectEntryInput { widget_id, role, label, command_id, value, enabled, disabled_reason, z_layer, ellipsized, full_label },
    );
}

pub(super) fn column_titles_for_draft(doc: &ProjectDocument, src_id: Option<&SheetId>) -> Vec<String> {
    let Some(id) = src_id else {
        return Vec::new();
    };
    let Some(ds) = doc.data_sheet(id).or_else(|| doc.result_sheet(id).and_then(|rs| rs.analyzable_data.as_ref())) else {
        return Vec::new();
    };
    match &ds.archetype {
        TableArchetype::Column(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Grouped(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Xy(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Contingency(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Survival(t) => t.cohorts.iter().map(|c| c.title.clone()).collect(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::MultipleVariables(t) => t.variables.iter().map(|v| v.title.clone()).collect(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| g.title.clone()).collect(),
    }
}

fn cld_status_message(method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::TukeyHsd
        | MultiplicityMethod::Bonferroni
        | MultiplicityMethod::HolmBonferroni
        | MultiplicityMethod::Hochberg
        | MultiplicityMethod::Hommel
        | MultiplicityMethod::Sidak
        | MultiplicityMethod::HolmSidak
        | MultiplicityMethod::GamesHowell
        | MultiplicityMethod::DunnRankSum
        | MultiplicityMethod::FisherLsd
        | MultiplicityMethod::NewmanKeuls
        | MultiplicityMethod::Duncan
        | MultiplicityMethod::Scheffe
        | MultiplicityMethod::DunnettT3
        | MultiplicityMethod::TamhaneT2 => "CLD supported: compact grouping letters (a, b, c) connect non-significantly different groups.",
        MultiplicityMethod::Dunnett { .. } | MultiplicityMethod::LinearTrend => {
            "CLD not applicable: Dunnett/Trend compare groups against a reference or linear contrast."
        }
        MultiplicityMethod::BenjaminiHochbergFdr | MultiplicityMethod::TwoStageBkyFdr | MultiplicityMethod::BenjaminiYekutieliFdr => {
            "CLD advisory: FDR-adjusted discovery thresholds do not define transitive equivalence letters."
        }
        MultiplicityMethod::None => "CLD inactive: select an all-pairwise FWER post-hoc test to generate letter groupings.",
    }
}

fn tab_label(locale: &str, tab: AnovaModalTab) -> &str {
    match tab {
        AnovaModalTab::ExperimentalDesign => tr(locale, "stat_params.tab.experimental_design"),
        AnovaModalTab::AssumptionsAndTest => tr(locale, "stat_params.tab.repeated_measures"),
        AnovaModalTab::MultipleComparisons => tr(locale, "stat_params.tab.multiple_comparisons"),
        AnovaModalTab::Options => tr(locale, "stat_params.tab.options"),
        AnovaModalTab::ResidualsAndPlots => tr(locale, "stat_params.tab.diagnostics"),
    }
}

fn localized_modal_title(locale: &str) -> String {
    let params = tr(locale, "anova.parameters_prefix");
    let family = tr(locale, "analysis.one_way_anova");
    format!("{params}: {family}")
}

fn pair_positions_at(m: usize, pair_idx: usize) -> Option<(usize, usize)> {
    let total = m.saturating_mul(m.saturating_sub(1)) / 2;
    if m < 2 || pair_idx >= total {
        return None;
    }
    let prefix = |pos_a: usize| -> usize { pos_a.saturating_mul(m.saturating_mul(2).saturating_sub(1 + pos_a)) / 2 };
    let mut lo = 0usize;
    let mut hi = m - 1;
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        if prefix(mid) <= pair_idx {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let start = prefix(lo);
    let pos_b = lo + 1 + (pair_idx - start);
    Some((lo, pos_b))
}

fn titles_fingerprint(titles: &[String], active_cols: &[usize]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    active_cols.len().hash(&mut h);
    for &c in active_cols {
        titles.get(c).hash(&mut h);
    }
    h.finish()
}

fn ensure_filtered_pairs_cache<'a>(
    state: &'a mut AnovaModalEguiState,
    needle: &str,
    active_cols: &[usize],
    titles: &[String],
    fingerprint: u64,
) -> &'a [(usize, usize)] {
    let cache_valid = state
        .selected_pairs_cache
        .as_ref()
        .is_some_and(|c| c.filter_lower == needle && c.titles_fingerprint == fingerprint && c.active_cols.as_slice() == active_cols);
    if !cache_valid {
        let titles_lower: Vec<String> = active_cols.iter().map(|&col| titles.get(col).map_or("col", String::as_str).to_lowercase()).collect();
        let col_matches: Vec<bool> = titles_lower.iter().map(|t| t.contains(needle)).collect();
        let may_cross_sep = needle.chars().any(|c| matches!(c, ' ' | 'v' | 's' | '.'));
        let mut pairs = Vec::new();
        if !may_cross_sep {
            let matching_positions: Vec<usize> = col_matches.iter().enumerate().filter_map(|(i, &m)| m.then_some(i)).collect();
            for (pos_a, &col_a) in active_cols.iter().enumerate() {
                if col_matches[pos_a] {
                    pairs.extend(active_cols.iter().skip(pos_a + 1).map(|&col_b| (col_a, col_b)));
                } else {
                    let start_m = matching_positions.partition_point(|&pos_b| pos_b <= pos_a);
                    pairs.extend(matching_positions[start_m..].iter().map(|&pos_b| (col_a, active_cols[pos_b])));
                }
            }
        } else {
            let mut scratch = String::with_capacity(64);
            for (pos_a, &col_a) in active_cols.iter().enumerate() {
                let la = &titles_lower[pos_a];
                for (offset, &col_b) in active_cols.iter().skip(pos_a + 1).enumerate() {
                    let pos_b = pos_a + 1 + offset;
                    if col_matches[pos_a] || col_matches[pos_b] {
                        pairs.push((col_a, col_b));
                        continue;
                    }
                    scratch.clear();
                    scratch.push_str(la);
                    scratch.push_str(" vs. ");
                    scratch.push_str(&titles_lower[pos_b]);
                    if scratch.contains(needle) {
                        pairs.push((col_a, col_b));
                    }
                }
            }
        }
        state.selected_pairs_cache = Some(SelectedPairsFilterCache {
            filter_lower: needle.to_owned(),
            active_cols: active_cols.to_vec(),
            titles_fingerprint: fingerprint,
            pairs,
        });
    }
    state.selected_pairs_cache.as_ref().map_or(&[], |c| c.pairs.as_slice())
}

#[cfg(test)]
mod tests {
    use super::{
        AnovaModalEguiState, AnovaModalTab, FrameInspectMeta, PendingUiIntents, Tokens, pair_positions_at, render_one_way_anova_modal,
        resolve_one_way_anova_banner,
    };
    use crate::UiApp;
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, MultiplicityMethod, OneWayAnovaSpec, ProjectDocument, SheetId,
        TableArchetype,
    };
    use curvebook_engine::Session;

    #[test]
    fn anova_modal_tabs_and_default_banner_resolve_cleanly() {
        assert_eq!(AnovaModalTab::ALL.len(), 5);
        assert_eq!(AnovaModalTab::from_slug("assumptions"), Some(AnovaModalTab::AssumptionsAndTest));
        assert_eq!(AnovaModalTab::from_slug("repeated_measures"), Some(AnovaModalTab::AssumptionsAndTest));
        let state = AnovaModalEguiState::default();
        assert_eq!(state.confidence_percent_draft, 95.0);
        let app = UiApp::new();
        assert!(resolve_one_way_anova_banner(&app).contains("ANOVA"));
    }

    #[test]
    fn selected_pairs_picker_virtualizes_250_plus_columns_and_filters_in_o_visible_bounds() {
        // Verify unranking bijection on small table first.
        let expected_4: Vec<(usize, usize)> = (0..4).flat_map(|a| ((a + 1)..4).map(move |b| (a, b))).collect();
        let actual_4: Vec<(usize, usize)> = (0..6).map(|k| pair_positions_at(4, k).expect("pair")).collect();
        assert_eq!(actual_4, expected_4);
        assert_eq!(pair_positions_at(1024, 523_775), Some((1022, 1023)));
        assert_eq!(pair_positions_at(1024, 523_776), None);

        for num_cols in [250usize, 1024usize] {
            let mut doc = ProjectDocument::new("Wide ANOVA").expect("doc");
            let sheet_id = SheetId::try_new("col-wide").expect("sheet id");
            let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, num_cols, 3).expect("column table");
            for (i, col) in tbl.data_sets.iter_mut().enumerate() {
                col.title = format!("Col{i}");
            }
            let ds = DataSheet::new(sheet_id.clone(), "Wide Table", TableArchetype::Column(tbl)).expect("datasheet");
            doc.add_data_sheet(ds).expect("add data sheet");
            let mut app = UiApp::from_session(Session::from_document(doc));
            let res_id = SheetId::try_new("res-wide").expect("res id");
            let mut spec = AnalysisSpec::new(res_id.clone(), sheet_id, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec");
            if let AnalysisKind::OneWayAnova(anova) = &mut spec.kind {
                anova.multiplicity.method = MultiplicityMethod::Sidak;
                anova.multiplicity.selected_pairs = Some(vec![(0, 1)]);
            }
            app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
            app.canvas_dialogs.edit_params =
                EditAnalysisParametersState { draft: Some(spec), active_tab: String::from("multiple_comparisons"), ..Default::default() };

            let ctx = egui::Context::default();
            let tokens = Tokens::default();
            let mut state = AnovaModalEguiState::default();
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let raw =
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                render_one_way_anova_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut intents);
            });
            out.textures_delta.clear();

            let pair_entries: Vec<&str> =
                meta.entries.iter().map(|e| e.widget_id.as_str()).filter(|id| id.starts_with("edit.selected_pair.")).collect();
            assert!(!pair_entries.is_empty(), "visible selected-pair chips must still render");
            assert!(pair_entries.len() <= 30, "expected O(visible) bounded inspect entries for {num_cols} columns, got {}", pair_entries.len());
            assert!(meta.entries.iter().any(|e| e.widget_id == "edit.selected_pairs.filter"));

            // Filter narrows to matching pairs (Col240 vs. ...) in O(visible) bounds.
            state.selected_pairs_filter = String::from("Col240");
            let mut meta_filtered = FrameInspectMeta::default();
            let mut intents_filtered = PendingUiIntents::default();
            let raw_filtered =
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
            let mut out_filtered = ctx.run_ui(raw_filtered, |ui| {
                render_one_way_anova_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta_filtered, &mut intents_filtered);
            });
            out_filtered.textures_delta.clear();
            let cached = state.selected_pairs_cache.as_ref().expect("filter cache populated");
            assert_eq!(cached.pairs.len(), num_cols - 1);
            let filtered_entries: Vec<&str> =
                meta_filtered.entries.iter().map(|e| e.widget_id.as_str()).filter(|id| id.starts_with("edit.selected_pair.")).collect();
            assert!(filtered_entries.len() <= 30);
            assert!(filtered_entries.iter().all(|id| id.contains(".240")));
        }
    }
}
