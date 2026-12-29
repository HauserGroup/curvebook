//! Untouched-dialog guard for all Analysis & Statistics dialogs (`docs/audit/classes.md`,
//! `docs/pitfalls.md` #36).
//!
//! Rule: "For a saved analysis, transform or layout with settings other than the defaults, open
//! the dialog, visit every tab, and confirm. The saved settings are identical."
//!
//! Scope: Every `AnalysisKind` variant routed to `stat_anova_modal`, `stats_modals`, or
//! `power_studio` (`NonlinearRegression` and `Transform` are explicitly delegated to
//! `fit-transform-guard`; `ImportedSnapshot` is verified read-only).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod adversarial;
mod cases_power;
mod cases_seeded;
mod cases_stats_cmp;
mod cases_stats_other;
mod edge_cases;
mod fixtures;
mod retention;

fn build_all_stats_analysis_cases() -> Vec<StatsDialogCase> {
    let mut all = cases_stats_cmp::build_comparison_and_anova_cases();
    all.extend(cases_stats_other::build_other_stats_cases());
    all
}

use std::collections::BTreeSet;

use curvebook_doc::{AnalysisKind, AnalysisKindId, AnalysisSpec, PValueFormat, ProjectDocument, ResultSheet, SheetId, StudyIntent};
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver;
use curvebook_ui_egui::egui_shell::inspect_bridge::{HybridCoexistenceArbiter, HybridModalSurface};
use curvebook_ui_egui::i18n::LocalePreset;
use serde_json::{Value, json};

use crate::prelude::*;

/// Ownership classification over every [`AnalysisKind`] variant.
///
/// Exhaustive match guarantees that adding any new [`AnalysisKind`] variant in the future fails
/// compilation here until it is covered or explicitly delegated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisOwnership {
    /// Owned and tested by this guard (`stat_anova_modal`, `stats_modals`, `power_studio`).
    StatsGuard,
    /// Explicitly delegated to `fit-transform-guard` (`fit_modal` and `transform_modals`).
    DelegatedFitTransform,
    /// Read-only imported result snapshot refused by `open_edit_parameters`.
    ReadOnlySnapshot,
}

const fn kind_id_of(kind: &AnalysisKind) -> AnalysisKindId {
    match kind {
        AnalysisKind::Transform(_) => AnalysisKindId::Transform,
        AnalysisKind::DescriptiveStats(_) => AnalysisKindId::DescriptiveStats,
        AnalysisKind::OutlierDetection(_) => AnalysisKindId::OutlierDetection,
        AnalysisKind::TwoGroupComparison(_) => AnalysisKindId::TwoGroupComparison,
        AnalysisKind::BlandAltman(_) => AnalysisKindId::BlandAltman,
        AnalysisKind::MultipleRowTTests(_) => AnalysisKindId::MultipleRowTTests,
        AnalysisKind::PassingBablok(_) => AnalysisKindId::PassingBablok,
        AnalysisKind::OneWayAnova(_) => AnalysisKindId::OneWayAnova,
        AnalysisKind::FactorialAnova(_) => AnalysisKindId::FactorialAnova,
        AnalysisKind::NestedComparison(_) => AnalysisKindId::NestedComparison,
        AnalysisKind::Contingency(_) => AnalysisKindId::Contingency,
        AnalysisKind::Survival(_) => AnalysisKindId::Survival,
        AnalysisKind::RocCurve(_) => AnalysisKindId::RocCurve,
        AnalysisKind::GeneralizedLinearModel(_) => AnalysisKindId::GeneralizedLinearModel,
        AnalysisKind::Multivariate(_) => AnalysisKindId::Multivariate,
        AnalysisKind::LinearRegression(_) => AnalysisKindId::LinearRegression,
        AnalysisKind::NonlinearRegression(_) => AnalysisKindId::NonlinearRegression,
        AnalysisKind::FitSplineLowess(_) => AnalysisKindId::FitSplineLowess,
        AnalysisKind::PValueStack(_) => AnalysisKindId::PValueStack,
        AnalysisKind::PowerAnalysis(_) => AnalysisKindId::PowerAnalysis,
        AnalysisKind::SimpleLogisticRegression(_) => AnalysisKindId::SimpleLogisticRegression,
        AnalysisKind::LeveneTest(_) => AnalysisKindId::LeveneTest,
        AnalysisKind::AreaUnderCurve(_) => AnalysisKindId::AreaUnderCurve,
        AnalysisKind::ImportedSnapshot(_) => AnalysisKindId::ImportedSnapshot,
        AnalysisKind::RowStatistics(_) => AnalysisKindId::RowStatistics,
        AnalysisKind::FractionOfTotal(_) => AnalysisKindId::FractionOfTotal,
        AnalysisKind::CurveCalculus(_) => AnalysisKindId::CurveCalculus,
        AnalysisKind::MonteCarloSimulation(_) => AnalysisKindId::MonteCarloSimulation,
        AnalysisKind::FrequencyDistribution(_) => AnalysisKindId::FrequencyDistribution,
        AnalysisKind::Ancova(_) => AnalysisKindId::Ancova,
        AnalysisKind::Manova(_) => AnalysisKindId::Manova,
        AnalysisKind::CompetingRisks(_) => AnalysisKindId::CompetingRisks,
        AnalysisKind::CochranMantelHaenszel(_) => AnalysisKindId::CochranMantelHaenszel,
    }
}

const fn classify_analysis_kind(kind: &AnalysisKind) -> AnalysisOwnership {
    match kind {
        // Delegated to `fit-transform-guard` (owns `fit_modal` and `transform_modals`).
        AnalysisKind::Transform(_) | AnalysisKind::NonlinearRegression(_) => AnalysisOwnership::DelegatedFitTransform,
        // Read-only imported result snapshots have no edit dialog; verified refused cleanly below.
        AnalysisKind::ImportedSnapshot(_) => AnalysisOwnership::ReadOnlySnapshot,
        // Every statistical, ANOVA, regression-stats, survival, contingency, multivariate,
        // descriptive, outlier, frequency, curve-ops, power, and Monte Carlo analysis dialog:
        AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::BlandAltman(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::PassingBablok(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::Survival(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::LinearRegression(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::PValueStack(_)
        | AnalysisKind::PowerAnalysis(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::MonteCarloSimulation(_)
        | AnalysisKind::FrequencyDistribution(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::Manova(_)
        | AnalysisKind::CompetingRisks(_)
        | AnalysisKind::CochranMantelHaenszel(_) => AnalysisOwnership::StatsGuard,
    }
}

const fn classify_kind_id(id: AnalysisKindId) -> AnalysisOwnership {
    match id {
        AnalysisKindId::Transform | AnalysisKindId::NonlinearRegression => AnalysisOwnership::DelegatedFitTransform,
        AnalysisKindId::ImportedSnapshot => AnalysisOwnership::ReadOnlySnapshot,
        AnalysisKindId::DescriptiveStats
        | AnalysisKindId::OutlierDetection
        | AnalysisKindId::TwoGroupComparison
        | AnalysisKindId::BlandAltman
        | AnalysisKindId::MultipleRowTTests
        | AnalysisKindId::PassingBablok
        | AnalysisKindId::OneWayAnova
        | AnalysisKindId::FactorialAnova
        | AnalysisKindId::NestedComparison
        | AnalysisKindId::Contingency
        | AnalysisKindId::Survival
        | AnalysisKindId::RocCurve
        | AnalysisKindId::GeneralizedLinearModel
        | AnalysisKindId::Multivariate
        | AnalysisKindId::LinearRegression
        | AnalysisKindId::FitSplineLowess
        | AnalysisKindId::PValueStack
        | AnalysisKindId::PowerAnalysis
        | AnalysisKindId::SimpleLogisticRegression
        | AnalysisKindId::LeveneTest
        | AnalysisKindId::AreaUnderCurve
        | AnalysisKindId::RowStatistics
        | AnalysisKindId::FractionOfTotal
        | AnalysisKindId::CurveCalculus
        | AnalysisKindId::MonteCarloSimulation
        | AnalysisKindId::FrequencyDistribution
        | AnalysisKindId::Ancova
        | AnalysisKindId::Manova
        | AnalysisKindId::CompetingRisks
        | AnalysisKindId::CochranMantelHaenszel => AnalysisOwnership::StatsGuard,
    }
}

#[derive(Debug, Clone)]
pub(super) struct SpecMeta {
    pub(super) confidence_percent: f64,
    pub(super) p_value_format: PValueFormat,
    pub(super) show_significance_stars: bool,
    pub(super) custom_title: Option<String>,
    pub(super) experimental_unit: Option<String>,
    pub(super) target_estimand: Option<String>,
    pub(super) study_intent: Option<StudyIntent>,
    pub(super) selected_data_sets: Vec<usize>,
}

impl SpecMeta {
    pub(super) fn default_meta() -> Self {
        Self {
            confidence_percent: 95.0,
            p_value_format: PValueFormat::FourDecimal,
            show_significance_stars: false,
            custom_title: None,
            experimental_unit: None,
            target_estimand: None,
            study_intent: None,
            selected_data_sets: Vec::new(),
        }
    }

    pub(super) fn non_default_a() -> Self {
        Self {
            confidence_percent: 99.0,
            p_value_format: PValueFormat::Apa,
            show_significance_stars: true,
            custom_title: Some(String::from("Saved Custom Title A")),
            experimental_unit: Some(String::from("mouse")),
            target_estimand: Some(String::from("mean diff vs control")),
            study_intent: Some(StudyIntent::PreSpecified),
            selected_data_sets: Vec::new(),
        }
    }

    pub(super) fn non_default_b() -> Self {
        Self {
            confidence_percent: 90.0,
            p_value_format: PValueFormat::new_custom(5, Some(1e-4)),
            show_significance_stars: true,
            custom_title: Some(String::from("Saved Custom Title B")),
            experimental_unit: Some(String::from("dish")),
            target_estimand: Some(String::from("ratio of medians")),
            study_intent: Some(StudyIntent::Exploratory),
            selected_data_sets: Vec::new(),
        }
    }

    pub(super) fn unicode_custom_conf() -> Self {
        Self {
            confidence_percent: 97.5,
            p_value_format: PValueFormat::new_custom(7, Some(1e-6)),
            show_significance_stars: true,
            custom_title: Some(String::from("Dose (\u{03bc}M) \u{2014} \u{03b1}=0.025")),
            experimental_unit: Some(String::from("rat \u{2014} cohort \u{03b1}")),
            target_estimand: Some(String::from("\u{0394} response")),
            study_intent: Some(StudyIntent::PreSpecified),
            selected_data_sets: Vec::new(),
        }
    }

    pub(super) fn with_selected(mut self, cols: Vec<usize>) -> Self {
        self.selected_data_sets = cols;
        self
    }
}

#[derive(Debug, Clone)]
pub(super) struct StatsDialogCase {
    pub(super) name: &'static str,
    pub(super) source_sheet_id: &'static str,
    pub(super) kind: AnalysisKind,
    pub(super) meta: SpecMeta,
    pub(super) allow_failed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CloseAction {
    ConfirmOk,
    ApplyThenOk,
    Cancel,
}

pub(super) fn diff_json(path: &str, before: &Value, after: &Value, diffs: &mut Vec<String>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(bm), Value::Object(am)) => {
            let mut keys: BTreeSet<&str> = BTreeSet::new();
            for k in bm.keys() {
                keys.insert(k.as_str());
            }
            for k in am.keys() {
                keys.insert(k.as_str());
            }
            for k in keys {
                let child_path = format!("{path}/{k}");
                match (bm.get(k), am.get(k)) {
                    (Some(bv), Some(av)) => diff_json(&child_path, bv, av, diffs),
                    (Some(bv), None) => diffs.push(format!("{child_path}: removed (was {bv})")),
                    (None, Some(av)) => diffs.push(format!("{child_path}: added (now {av})")),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(ba), Value::Array(aa)) => {
            let max_len = ba.len().max(aa.len());
            for i in 0..max_len {
                let child_path = format!("{path}/{i}");
                match (ba.get(i), aa.get(i)) {
                    (Some(bv), Some(av)) => diff_json(&child_path, bv, av, diffs),
                    (Some(bv), None) => diffs.push(format!("{child_path}: removed (was {bv})")),
                    (None, Some(av)) => diffs.push(format!("{child_path}: added (now {av})")),
                    (None, None) => {}
                }
            }
        }
        _ => {
            diffs.push(format!("{path}: before={before}, after={after}"));
        }
    }
}

pub(super) fn build_run_params(res_id: &str, case: &StatsDialogCase) -> Result<Value, String> {
    let kind_val = serde_json::to_value(&case.kind).map_err(|e| format!("serialize kind: {e}"))?;
    let mut payload = json!({
        "sheet_id": res_id,
        "source_sheet_id": case.source_sheet_id,
        "kind": kind_val,
        "confidence_percent": case.meta.confidence_percent,
        "selected_data_sets": case.meta.selected_data_sets,
        "p_value_format": case.meta.p_value_format,
        "show_significance_stars": case.meta.show_significance_stars,
    });
    let obj = payload.as_object_mut().ok_or_else(|| String::from("payload must be JSON object"))?;
    if let Some(ref title) = case.meta.custom_title {
        obj.insert(String::from("title"), json!(title));
    }
    if let Some(ref unit) = case.meta.experimental_unit {
        obj.insert(String::from("experimental_unit"), json!(unit));
    }
    if let Some(ref est) = case.meta.target_estimand {
        obj.insert(String::from("target_estimand"), json!(est));
    }
    if let Some(intent) = case.meta.study_intent {
        obj.insert(String::from("study_intent"), json!(intent));
    }
    if case.allow_failed {
        obj.insert(String::from("allow_failed"), json!(true));
    }
    Ok(payload)
}

pub(super) fn make_driver_for_locale(doc: ProjectDocument, locale: &str) -> EguiHumanPathDriver<'static, ShellTestState> {
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.locale = locale.to_owned();
    app.locale_preset = LocalePreset::for_locale(locale);
    app.sync_views();
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens)
}

pub(super) fn force_close_dialog(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) {
    driver.state_mut().app.canvas_dialogs.close_dialog();
    driver.state_mut().last_intent_error = None;
    sync_app_to_driver(driver);
}

pub(super) fn visit_all_dialog_tabs(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    surface: HybridModalSurface,
    case_label: &str,
    focus_blur_inputs: bool,
) -> Result<(usize, usize), String> {
    let mut touched_textboxes = BTreeSet::new();
    let touch_visible_inputs = |drv: &mut EguiHumanPathDriver<'_, ShellTestState>, touched: &mut BTreeSet<String>| -> Result<(), String> {
        if !focus_blur_inputs {
            return Ok(());
        }
        // Discover both on-screen and below-the-fold widgets by scrolling down in steps until no
        // new widget IDs appear, then returning to the top of the modal scroll area.
        let scan_all_role_wids = |drv: &mut EguiHumanPathDriver<'_, ShellTestState>| -> (Vec<String>, Vec<String>) {
            let mut seen_all = BTreeSet::new();
            let mut input_wids = Vec::new();
            let mut disc_wids = Vec::new();
            let mut collect = |drv: &EguiHumanPathDriver<'_, ShellTestState>| -> usize {
                let mut added = 0usize;
                for e in &drv.frame_meta().entries {
                    if seen_all.insert(e.widget_id.clone()) {
                        added += 1;
                        if e.enabled {
                            if matches!(e.role.as_str(), "textbox" | "input" | "textinput" | "spinbutton") {
                                input_wids.push(e.widget_id.clone());
                            } else if e.role == "disclosure" {
                                disc_wids.push(e.widget_id.clone());
                            }
                        }
                    }
                }
                added
            };
            collect(drv);
            if let Some(dlg_rect) = drv.state().dialog_rect_pt {
                let mut steps_down = 0usize;
                for _ in 0..6 {
                    let _ = drv.wheel_at(dlg_rect.center(), Vec2::new(0.0, -240.0));
                    steps_down += 1;
                    if collect(drv) == 0 {
                        break;
                    }
                }
                for _ in 0..steps_down {
                    let _ = drv.wheel_at(dlg_rect.center(), Vec2::new(0.0, 240.0));
                }
            }
            (input_wids, disc_wids)
        };
        let touch_wids =
            |drv: &mut EguiHumanPathDriver<'_, ShellTestState>, touched: &mut BTreeSet<String>, wids: Vec<String>| -> Result<(), String> {
                for wid in wids {
                    if !touched.insert(wid.clone()) {
                        continue;
                    }
                    scroll_modal_until_visible(drv, &wid);
                    let Some(entry) = drv.frame_meta().find_by_widget_id(&wid) else {
                        continue;
                    };
                    if !entry.enabled || !entry.clipped_rect.is_positive() || entry.clipped_rect.height() < 6.0 {
                        continue;
                    }
                    drv.click_widget_id(&wid).map_err(|e| format!("{case_label}: focus input `{wid}`: {e}"))?;
                    drv.press_egui_key(Key::Tab, Modifiers::NONE);
                    drv.run_settled();
                    if let Some(err) = drv.state().last_intent_error.clone() {
                        return Err(format!("{case_label}: intent error leaving input `{wid}` untouched: {err}"));
                    }
                }
                Ok(())
            };
        let (initial_inputs, disclosures) = scan_all_role_wids(drv);
        touch_wids(drv, touched, initial_inputs)?;
        for dwid in disclosures {
            scroll_modal_until_visible(drv, &dwid);
            if drv.frame_meta().find_by_widget_id(&dwid).is_none_or(|e| !e.enabled || !e.clipped_rect.is_positive()) {
                continue;
            }
            let _ = drv.click_widget_id(&dwid);
            let (revealed_inputs, _) = scan_all_role_wids(drv);
            touch_wids(drv, touched, revealed_inputs)?;
            scroll_modal_until_visible(drv, &dwid);
            if drv.frame_meta().find_by_widget_id(&dwid).is_some_and(|e| e.enabled && e.clipped_rect.is_positive()) {
                let _ = drv.click_widget_id(&dwid);
            }
        }
        Ok(())
    };

    match surface {
        HybridModalSurface::EguiPowerStudio => {
            touch_visible_inputs(driver, &mut touched_textboxes)?;
            let mut visited = 1usize; // Stage 1 already settled on open
            for stage_wid in ["power.stage.2", "power.stage.3", "power.stage.4"] {
                let entry = driver
                    .frame_meta()
                    .find_by_widget_id(stage_wid)
                    .ok_or_else(|| format!("{case_label}: missing Power Studio stage `{stage_wid}`"))?;
                if !entry.enabled {
                    let reason = entry.disabled_reason.as_deref().unwrap_or("<no reason>");
                    let pw_err = driver.state().app.canvas_dialogs.power_wizard.validation_error.as_deref();
                    return Err(format!(
                        "{case_label}: Power Studio stage `{stage_wid}` disabled on untouched saved spec (reason=`{reason}`, pw_validation={pw_err:?})"
                    ));
                }
                driver.click_widget_id(stage_wid).map_err(|e| format!("{case_label}: click `{stage_wid}`: {e}"))?;
                if let Some(err) = driver.state().last_intent_error.clone() {
                    return Err(format!("{case_label}: intent error visiting `{stage_wid}`: {err}"));
                }
                touch_visible_inputs(driver, &mut touched_textboxes)?;
                visited += 1;
            }
            for sub_wid in ["power.tab.narrative", "power.tab.curve", "power.tab.sensitivity", "power.tab.retrodesign"] {
                let entry = driver
                    .frame_meta()
                    .find_by_widget_id(sub_wid)
                    .ok_or_else(|| format!("{case_label}: missing Power Studio Stage 4 sub-tab `{sub_wid}`"))?;
                if !entry.enabled {
                    let reason = entry.disabled_reason.as_deref().unwrap_or("<no reason>");
                    return Err(format!("{case_label}: Power Studio sub-tab `{sub_wid}` disabled (reason=`{reason}`)"));
                }
                driver.click_widget_id(sub_wid).map_err(|e| format!("{case_label}: click `{sub_wid}`: {e}"))?;
                if let Some(err) = driver.state().last_intent_error.clone() {
                    return Err(format!("{case_label}: intent error visiting `{sub_wid}`: {err}"));
                }
                touch_visible_inputs(driver, &mut touched_textboxes)?;
                visited += 1;
            }
            // Return to Stage 1 so re-entry across all 4 stages is exercised.
            driver.click_widget_id("power.stage.1").map_err(|e| format!("{case_label}: revisit `power.stage.1`: {e}"))?;
            if let Some(err) = driver.state().last_intent_error.clone() {
                return Err(format!("{case_label}: intent error revisiting `power.stage.1`: {err}"));
            }
            Ok((visited, touched_textboxes.len()))
        }
        HybridModalSurface::EguiOneWayAnova | HybridModalSurface::EguiStatParams => {
            let tab_ids: Vec<String> =
                driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("edit.tab.")).map(|e| e.widget_id.clone()).collect();
            if tab_ids.is_empty() {
                return Err(format!("{case_label}: expected at least one `edit.tab.*` tab in {surface:?}"));
            }
            let mut visited = 0usize;
            for tab_wid in &tab_ids {
                let Some(entry) = driver.frame_meta().find_by_widget_id(tab_wid) else {
                    continue;
                };
                if !entry.enabled {
                    continue;
                }
                driver.click_widget_id(tab_wid).map_err(|e| format!("{case_label}: click tab `{tab_wid}`: {e}"))?;
                if let Some(err) = driver.state().last_intent_error.clone() {
                    return Err(format!("{case_label}: intent error visiting tab `{tab_wid}`: {err}"));
                }
                touch_visible_inputs(driver, &mut touched_textboxes)?;
                visited += 1;
            }
            // Return to the first enabled tab so re-entry sync on the initial tab is also exercised.
            if let Some(first_enabled) = tab_ids.iter().find(|wid| driver.frame_meta().find_by_widget_id(wid).is_some_and(|e| e.enabled)) {
                driver.click_widget_id(first_enabled).map_err(|e| format!("{case_label}: revisit `{first_enabled}`: {e}"))?;
                if let Some(err) = driver.state().last_intent_error.clone() {
                    return Err(format!("{case_label}: intent error revisiting `{first_enabled}`: {err}"));
                }
            }
            Ok((visited, touched_textboxes.len()))
        }
        other => Err(format!("{case_label}: unexpected modal surface {other:?} for statistical analysis")),
    }
}

pub(super) fn run_single_case(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    case: &StatsDialogCase,
    res_id_str: &str,
    locale: &str,
    close_action: CloseAction,
    focus_blur_inputs: bool,
) -> Result<usize, String> {
    let label = format!("{} [kind={:?}, locale={locale}, close={close_action:?}]", case.name, kind_id_of(&case.kind));
    driver.state_mut().last_intent_error = None;

    // 1. Save the non-default analysis via the public `analysis.run` JSON command.
    let run_params = build_run_params(res_id_str, case)?;
    driver.state_mut().app.execute_command("analysis.run", run_params).map_err(|e| format!("{label}: setup `analysis.run` failed: {e}"))?;
    let rs_id = SheetId::try_new(res_id_str).map_err(|e| format!("{label}: sheet id: {e}"))?;

    let before_spec = driver
        .state()
        .app
        .document()
        .result_sheet(&rs_id)
        .ok_or_else(|| format!("{label}: missing saved result sheet `{res_id_str}`"))?
        .analysis
        .clone();
    let before_json = serde_json::to_value(&before_spec).map_err(|e| format!("{label}: serialize before spec: {e}"))?;

    // 2. Open the real edit-parameters dialog via the UI path.
    let opened = {
        let doc = driver.state().app.document().clone();
        driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc, &rs_id)
    };
    if !opened {
        return Err(format!("{label}: `open_edit_parameters` returned false"));
    }
    sync_app_to_driver(driver);

    let surface = HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface;
    if !matches!(surface, HybridModalSurface::EguiStatParams | HybridModalSurface::EguiOneWayAnova | HybridModalSurface::EguiPowerStudio) {
        force_close_dialog(driver);
        return Err(format!("{label}: expected stats/ANOVA/power modal surface, got {surface:?}"));
    }

    // 3. Visit every enabled tab / stage / sub-tab of the dialog.
    let (_visited_tabs, touched_inputs) = match visit_all_dialog_tabs(driver, surface, &label, focus_blur_inputs) {
        Ok(counts) => counts,
        Err(err) => {
            force_close_dialog(driver);
            return Err(err);
        }
    };

    // 4. Optional Apply check, then Confirm via `modal.ok` (or dismiss via `modal.cancel`).
    if close_action == CloseAction::ApplyThenOk {
        let Some(apply_entry) = driver.frame_meta().find_by_widget_id("modal.apply") else {
            force_close_dialog(driver);
            return Err(format!("{label}: missing `modal.apply` button in {surface:?}"));
        };
        if !apply_entry.enabled {
            let reason = apply_entry.disabled_reason.as_deref().unwrap_or("<no disabled_reason>").to_owned();
            force_close_dialog(driver);
            return Err(format!("{label}: `modal.apply` is DISABLED on untouched dialog (reason=`{reason}`)"));
        }
        if let Err(err) = driver.click_widget_id("modal.apply") {
            force_close_dialog(driver);
            return Err(format!("{label}: clicking `modal.apply` failed: {err}"));
        }
        if let Some(err) = driver.state().last_intent_error.clone() {
            force_close_dialog(driver);
            return Err(format!("{label}: `modal.apply` triggered intent error: {err}"));
        }
        let mid_spec =
            driver.state().app.document().result_sheet(&rs_id).ok_or_else(|| format!("{label}: missing result sheet after Apply"))?.analysis.clone();
        let mid_json = serde_json::to_value(&mid_spec).map_err(|e| format!("{label}: serialize mid spec: {e}"))?;
        let mut mid_diffs = Vec::new();
        diff_json("", &before_json, &mid_json, &mut mid_diffs);
        if !mid_diffs.is_empty() {
            force_close_dialog(driver);
            return Err(format!("{label}: saved AnalysisSpec mutated after untouched Apply:\n  {}", mid_diffs.join("\n  ")));
        }
    }

    let btn_wid = match close_action {
        CloseAction::ConfirmOk | CloseAction::ApplyThenOk => "modal.ok",
        CloseAction::Cancel => "modal.cancel",
    };
    let Some(btn_entry) = driver.frame_meta().find_by_widget_id(btn_wid) else {
        force_close_dialog(driver);
        return Err(format!("{label}: missing `{btn_wid}` button in {surface:?}"));
    };
    if !btn_entry.enabled {
        let reason = btn_entry.disabled_reason.as_deref().unwrap_or("<no disabled_reason>").to_owned();
        let pw_err = driver.state().app.canvas_dialogs.power_wizard.validation_error.clone();
        let dunnett_err = driver.state().app.canvas_dialogs.edit_params.dunnett_control_error(driver.state().app.document());
        force_close_dialog(driver);
        return Err(format!(
            "{label}: `{btn_wid}` is DISABLED on untouched saved dialog (reason=`{reason}`, pw_validation={pw_err:?}, dunnett_err={dunnett_err:?})"
        ));
    }

    if let Err(err) = driver.click_widget_id(btn_wid) {
        force_close_dialog(driver);
        return Err(format!("{label}: clicking `{btn_wid}` failed: {err}"));
    }
    if let Some(err) = driver.state().last_intent_error.clone() {
        force_close_dialog(driver);
        return Err(format!("{label}: `{btn_wid}` triggered intent error: {err}"));
    }
    if driver.state().app.canvas_dialogs.active_dialog != ActiveDialog::None {
        let active = driver.state().app.canvas_dialogs.active_dialog.clone();
        force_close_dialog(driver);
        return Err(format!("{label}: dialog failed to close after `{btn_wid}` (still {active:?})"));
    }

    // 5. Compare serialized `AnalysisSpec` before vs after: every field must be identical!
    let after_spec = driver
        .state()
        .app
        .document()
        .result_sheet(&rs_id)
        .ok_or_else(|| format!("{label}: missing result sheet `{res_id_str}` after `{btn_wid}`"))?
        .analysis
        .clone();
    let after_json = serde_json::to_value(&after_spec).map_err(|e| format!("{label}: serialize after spec: {e}"))?;

    let mut diffs = Vec::new();
    diff_json("", &before_json, &after_json, &mut diffs);
    if !diffs.is_empty() {
        return Err(format!("{label}: saved AnalysisSpec mutated after untouched `{btn_wid}`:\n  {}", diffs.join("\n  ")));
    }
    Ok(touched_inputs)
}

pub(super) fn run_case_batch(cases: &[StatsDialogCase], locale: &str, close_action: CloseAction, id_prefix: &str) -> Result<usize, String> {
    let (ran, _) = run_case_batch_with_opts(cases, locale, close_action, id_prefix, false)?;
    Ok(ran)
}

pub(super) fn run_case_batch_with_opts(
    cases: &[StatsDialogCase],
    locale: &str,
    close_action: CloseAction,
    id_prefix: &str,
    focus_blur_inputs: bool,
) -> Result<(usize, usize), String> {
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, locale);
    let mut failures = Vec::new();
    let mut total_touched = 0usize;
    for (idx, case) in cases.iter().enumerate() {
        assert_eq!(
            classify_analysis_kind(&case.kind),
            AnalysisOwnership::StatsGuard,
            "case `{}` has non-StatsGuard kind {:?}",
            case.name,
            kind_id_of(&case.kind)
        );
        let res_id = format!("{id_prefix}-{idx:03}");
        match run_single_case(&mut driver, case, &res_id, locale, close_action, focus_blur_inputs) {
            Ok(touched) => total_touched += touched,
            Err(err) => failures.push(err),
        }
    }
    if !failures.is_empty() {
        return Err(format!(
            "{} of {} case(s) FAILED (locale={locale}, close={close_action:?}):\n\n{}",
            failures.len(),
            cases.len(),
            failures.join("\n\n")
        ));
    }
    Ok((cases.len(), total_touched))
}

#[test]
fn untouched_stats_dialogs_exhaustive_kind_coverage_and_imported_snapshot() -> TestRes {
    let mut all_cases = build_all_stats_analysis_cases();
    let power_cases = cases_power::build_power_studio_cases();
    // Ensure all 9 PowerTestFamily variants are covered.
    let covered_families: HashSet<curvebook_doc::PowerTestFamily> = power_cases
        .iter()
        .filter_map(|c| match &c.kind {
            AnalysisKind::PowerAnalysis(p) => Some(p.family),
            _ => None,
        })
        .collect();
    for fam in curvebook_doc::PowerTestFamily::ALL {
        ensure(covered_families.contains(&fam), format!("missing PowerTestFamily::{fam:?}"))?;
    }
    all_cases.extend(power_cases);

    // Verify 100% coverage of every non-delegated, non-read-only `AnalysisKindId`.
    let covered: BTreeSet<AnalysisKindId> = all_cases.iter().map(|c| kind_id_of(&c.kind)).collect();
    let expected: BTreeSet<AnalysisKindId> =
        AnalysisKindId::ALL.into_iter().filter(|&id| classify_kind_id(id) == AnalysisOwnership::StatsGuard).collect();
    let missing: Vec<AnalysisKindId> = expected.difference(&covered).copied().collect();
    ensure(missing.is_empty(), format!("missing StatsGuard coverage for AnalysisKindId(s): {missing:?}"))?;

    // Verify read-only `ImportedSnapshot` is refused cleanly without mutating its spec.
    let mut doc = fixtures::build_all_stats_archetypes_doc()?;
    let imp_id = SheetId::new("res-imported-ro");
    let imp_spec = AnalysisSpec::new_imported_snapshot(imp_id.clone(), Some(SheetId::new(fixtures::DS_COL_UNPAIRED)), "Imported One-Way ANOVA")
        .map_err(|e| e.to_string())?;
    assert_eq!(classify_analysis_kind(&imp_spec.kind), AnalysisOwnership::ReadOnlySnapshot);
    let imp_before = serde_json::to_value(&imp_spec).map_err(|e| e.to_string())?;
    doc.add_result_sheet(ResultSheet::new_imported(imp_spec, "pzfx", "Imported One-Way ANOVA", "snapshot").map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    let snap = app.document().clone();
    ensure(!app.canvas_dialogs.open_edit_parameters(&snap, &imp_id), "ImportedSnapshot must be refused by open_edit_parameters")?;
    let imp_after =
        serde_json::to_value(&app.document().result_sheet(&imp_id).ok_or("missing imported sheet")?.analysis).map_err(|e| e.to_string())?;
    ensure(imp_before == imp_after, "ImportedSnapshot spec changed after refused open")
}

#[test]
fn untouched_stats_dialogs_comparison_and_anova_roundtrip() -> TestRes {
    let cases: Vec<StatsDialogCase> = build_all_stats_analysis_cases()
        .into_iter()
        .filter(|c| {
            matches!(
                c.kind,
                AnalysisKind::TwoGroupComparison(_)
                    | AnalysisKind::OneWayAnova(_)
                    | AnalysisKind::FactorialAnova(_)
                    | AnalysisKind::NestedComparison(_)
                    | AnalysisKind::MultipleRowTTests(_)
                    | AnalysisKind::Ancova(_)
                    | AnalysisKind::Manova(_)
                    | AnalysisKind::LeveneTest(_)
            )
        })
        .collect();
    let ran = run_case_batch(&cases, "en", CloseAction::ConfirmOk, "res-cmp")?;
    ensure(ran >= 30, format!("expected >=30 comparison/ANOVA cases, ran {ran}"))
}

#[test]
fn untouched_stats_dialogs_regression_survival_mv_roundtrip() -> TestRes {
    let cases: Vec<StatsDialogCase> = build_all_stats_analysis_cases()
        .into_iter()
        .filter(|c| {
            matches!(
                c.kind,
                AnalysisKind::LinearRegression(_)
                    | AnalysisKind::SimpleLogisticRegression(_)
                    | AnalysisKind::GeneralizedLinearModel(_)
                    | AnalysisKind::Survival(_)
                    | AnalysisKind::CompetingRisks(_)
                    | AnalysisKind::Multivariate(_)
                    | AnalysisKind::PassingBablok(_)
                    | AnalysisKind::BlandAltman(_)
                    | AnalysisKind::RocCurve(_)
                    | AnalysisKind::FitSplineLowess(_)
            )
        })
        .collect();
    let ran = run_case_batch(&cases, "en", CloseAction::ConfirmOk, "res-reg")?;
    ensure(ran >= 25, format!("expected >=25 regression/survival/MV cases, ran {ran}"))
}

#[test]
fn untouched_stats_dialogs_descriptive_categorical_ops_roundtrip() -> TestRes {
    let cases: Vec<StatsDialogCase> = build_all_stats_analysis_cases()
        .into_iter()
        .filter(|c| {
            matches!(
                c.kind,
                AnalysisKind::DescriptiveStats(_)
                    | AnalysisKind::OutlierDetection(_)
                    | AnalysisKind::Contingency(_)
                    | AnalysisKind::CochranMantelHaenszel(_)
                    | AnalysisKind::PValueStack(_)
                    | AnalysisKind::AreaUnderCurve(_)
                    | AnalysisKind::RowStatistics(_)
                    | AnalysisKind::FractionOfTotal(_)
                    | AnalysisKind::CurveCalculus(_)
                    | AnalysisKind::FrequencyDistribution(_)
                    | AnalysisKind::MonteCarloSimulation(_)
            )
        })
        .collect();
    let ran = run_case_batch(&cases, "en", CloseAction::ConfirmOk, "res-ops")?;
    ensure(ran >= 24, format!("expected >=24 descriptive/categorical/ops cases, ran {ran}"))
}

#[test]
fn untouched_stats_dialogs_apply_then_ok_roundtrip() -> TestRes {
    let pick_names = [
        "descriptive_small_floats_high_precision",
        "two_group_paired_t_tost_bf_boot",
        "two_group_tiny_floats_tost_bf_onesample",
        "one_way_anova_rm_sphericity_override_none",
        "one_way_anova_trimmed_4dec",
        "factorial_anova_2way_rm_hf_dunnett",
        "linear_regression_small_floats_and_summary_sd",
        "auc_first_point_bailer",
        "frequency_explicit_width_centers_gaussian",
        "survival_km_3cohort_rmst_trend_mult",
    ];
    let cases: Vec<StatsDialogCase> = build_all_stats_analysis_cases().into_iter().filter(|c| pick_names.contains(&c.name)).collect();
    let ran = run_case_batch(&cases, "en", CloseAction::ApplyThenOk, "res-apply")?;
    ensure(ran == pick_names.len(), format!("expected {} apply cases, ran {ran}", pick_names.len()))
}

#[test]
fn untouched_power_studio_unpaired_and_one_sample_t_roundtrip() -> TestRes {
    let cases: Vec<StatsDialogCase> = cases_power::build_power_studio_cases()
        .into_iter()
        .filter(|c| {
            matches!(
                c.kind,
                AnalysisKind::PowerAnalysis(ref p)
                    if matches!(p.family, curvebook_doc::PowerTestFamily::TwoSampleUnpairedT | curvebook_doc::PowerTestFamily::OneSampleT)
            )
        })
        .collect();
    let ran = run_case_batch(&cases, "en", CloseAction::ConfirmOk, "res-pwr-ut")?;
    ensure(ran >= 9, format!("expected >=9 Power Studio unpaired/one-sample t cases, ran {ran}"))
}

#[test]
fn untouched_power_studio_paired_t_and_anova_roundtrip() -> TestRes {
    let cases: Vec<StatsDialogCase> = cases_power::build_power_studio_cases()
        .into_iter()
        .filter(|c| {
            matches!(
                c.kind,
                AnalysisKind::PowerAnalysis(ref p)
                    if matches!(p.family, curvebook_doc::PowerTestFamily::TwoSamplePairedT | curvebook_doc::PowerTestFamily::OneWayAnova)
            )
        })
        .collect();
    let ran = run_case_batch(&cases, "en", CloseAction::ConfirmOk, "res-pwr-pa")?;
    ensure(ran >= 9, format!("expected >=9 Power Studio paired-t/ANOVA cases, ran {ran}"))
}

#[test]
fn untouched_power_studio_prop_corr_chi2_reg_surv_roundtrip() -> TestRes {
    let cases: Vec<StatsDialogCase> = cases_power::build_power_studio_cases()
        .into_iter()
        .filter(|c| {
            matches!(
                c.kind,
                AnalysisKind::PowerAnalysis(ref p)
                    if matches!(
                        p.family,
                        curvebook_doc::PowerTestFamily::TwoProportions
                            | curvebook_doc::PowerTestFamily::Correlation
                            | curvebook_doc::PowerTestFamily::ChiSquare
                            | curvebook_doc::PowerTestFamily::SimpleLinearRegression
                            | curvebook_doc::PowerTestFamily::LogRankSurvival
                    )
            )
        })
        .collect();
    let ran = run_case_batch(&cases, "en", CloseAction::ConfirmOk, "res-pwr-o")?;
    ensure(ran >= 12, format!("expected >=12 Power Studio prop/corr/chi2/reg/surv cases, ran {ran}"))
}

#[test]
fn untouched_stats_dialogs_seeded_random_non_default_sweep() -> TestRes {
    let cases = cases_seeded::build_seeded_random_cases(0x2026_1229_57A7_5001);
    let ran = run_case_batch(&cases, "en", CloseAction::ConfirmOk, "res-seed")?;
    ensure(ran >= 12, format!("expected >=12 seeded random cases, ran {ran}"))
}

#[test]
fn untouched_stats_dialogs_cancel_leaves_spec_unchanged() -> TestRes {
    let mut all_stats = build_all_stats_analysis_cases();
    let pick_names = [
        "descriptive_full_non_default_col",
        "two_group_paired_t_tost_bf_boot",
        "one_way_anova_rm_hf_sphericity",
        "factorial_anova_2way_rm_hf_dunnett",
        "linear_regression_ols_fixed_point_range",
        "survival_km_3cohort_rmst_trend_mult",
        "glm_linear_weighted_sandwich_profile",
        "multivariate_clustering_full_non_default",
        "auc_fixed_baseline_bounds_per_subject",
        "frequency_explicit_width_centers_gaussian",
    ];
    let mut cancel_cases: Vec<StatsDialogCase> = all_stats.drain(..).filter(|c| pick_names.contains(&c.name)).collect();
    if let Some(p) = cases_power::build_power_studio_cases().into_iter().next() {
        cancel_cases.push(p);
    }
    let ran = run_case_batch(&cancel_cases, "en", CloseAction::Cancel, "res-cancel")?;
    ensure(ran == pick_names.len() + 1, format!("expected {} cancel cases, ran {ran}", pick_names.len() + 1))
}

#[test]
fn untouched_stats_dialogs_comma_locale_numeric_roundtrip() -> TestRes {
    run_locale_numeric_slice("de", false, NumericSlicePart::Stats)?;
    run_locale_numeric_slice("de", false, NumericSlicePart::Power)
}

#[test]
fn untouched_stats_dialogs_focus_blur_stats_en() -> TestRes {
    run_locale_numeric_slice("en", true, NumericSlicePart::Stats)
}

#[test]
fn untouched_stats_dialogs_focus_blur_power_en() -> TestRes {
    run_locale_numeric_slice("en", true, NumericSlicePart::Power)
}

#[test]
fn untouched_stats_dialogs_focus_blur_stats_de() -> TestRes {
    run_locale_numeric_slice("de", true, NumericSlicePart::Stats)
}

#[test]
fn untouched_stats_dialogs_focus_blur_power_de() -> TestRes {
    run_locale_numeric_slice("de", true, NumericSlicePart::Power)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NumericSlicePart {
    Stats,
    Power,
}

fn run_locale_numeric_slice(locale: &str, focus_blur_inputs: bool, part: NumericSlicePart) -> TestRes {
    let numeric_names = [
        "descriptive_full_non_default_col",
        "descriptive_small_floats_high_precision",
        "outlier_grubbs_iterative",
        "outlier_rout_custom_q",
        "two_group_paired_t_tost_bf_boot",
        "two_group_tiny_floats_tost_bf_onesample",
        "two_group_yuen_four_decimal_trim",
        "two_group_one_sample_ratio_tiny",
        "one_way_anova_trimmed_4dec",
        "one_way_anova_rm_hf_sphericity",
        "linear_regression_ols_fixed_point_range",
        "linear_regression_small_floats_and_summary_sd",
        "linear_regression_deming_tiny_sds",
        "simple_logistic_cutoff_window",
        "roc_hanley_cutpoint",
        "roc_newcombe_small_cutpoint",
        "auc_fixed_baseline_bounds_per_subject",
        "auc_first_point_bailer",
        "frequency_explicit_width_centers_gaussian",
        "curve_calculus_integral_baseline",
        "curve_calculus_lowess",
        "pvalue_stack_holm_sidak_col",
        "competing_risks_rho_linear_ci",
        "survival_km_3cohort_rmst_trend_mult",
        "multivariate_clustering_full_non_default",
    ];
    let power_names = [
        "power_unpaired_t_mean_diff_unequal_sd_samplesize",
        "power_paired_t_mean_diff_sd_corr_samplesize",
        "power_paired_t_small_floats_high_corr",
        "power_paired_t_paired_diff_direct_power",
        "power_linear_reg_slope_samplesize",
        "power_log_rank_freedman_hr_event_probs",
        "power_log_rank_small_hr_and_probs",
        "power_unpaired_t_mde_unequal_sd_small_alpha",
        "power_unpaired_t_wide_alpha_and_precise_power",
        "power_unpaired_t_high_target_power_repeating_alpha",
        "power_unpaired_t_low_target_power",
    ];
    let (slice, expected_len, min_touched, part_tag): (Vec<StatsDialogCase>, usize, usize, &str) = match part {
        NumericSlicePart::Stats => {
            (build_all_stats_analysis_cases().into_iter().filter(|c| numeric_names.contains(&c.name)).collect(), numeric_names.len(), 40, "st")
        }
        NumericSlicePart::Power => {
            (cases_power::build_power_studio_cases().into_iter().filter(|c| power_names.contains(&c.name)).collect(), power_names.len(), 20, "pw")
        }
    };
    let tag = if focus_blur_inputs { format!("res-fb-{part_tag}-{locale}") } else { format!("res-loc-{part_tag}-{locale}") };
    let (ran, touched) = run_case_batch_with_opts(&slice, locale, CloseAction::ConfirmOk, &tag, focus_blur_inputs)?;
    if focus_blur_inputs {
        ensure(
            touched >= min_touched,
            format!("expected >={min_touched} focused+blurred inputs across {part:?} dialogs (locale={locale}), got {touched}"),
        )?;
    }
    ensure(ran == expected_len, format!("expected {expected_len} locale cases for {part:?}, ran {ran}"))
}
