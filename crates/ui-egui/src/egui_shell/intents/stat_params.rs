//! Typed executors for `StatParamsIntent` and `AnalyzePickerIntent` (retiring pre-R15 `views/*` custom dispatch).

use curvebook_doc::{
    AnalysisKind, MultiplicityMethod, PValueFormat, RepeatedMeasuresDesign, ResidualCovariance, SurvivalAnalysisSpec, TwoGroupMethod,
};
use curvebook_engine::EngineError;
use curvebook_math::SafeClamp;

use super::{AnalyzePickerIntent, StatParamsIntent, UiIntentOutcome};
use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, DuplicateChoice, EditAnalysisParametersState};
use crate::modal_predicates::{r1_sphericity_or_reml_control, r3_control_column_picker, r7_correlation_heatmap_toggle, r9_pvalue_precision_spinner};

fn conflict(msg: impl Into<String>) -> EngineError {
    EngineError::with_code(curvebook_doc::ErrorCode::Conflict, msg.into())
}

fn source_sheet_col_count(app: &UiApp) -> usize {
    let doc = app.document();
    let Some(draft) = app.canvas_dialogs.edit_params.draft.as_ref() else {
        return 0;
    };
    let Some(src_id) = draft.source_sheet_id.as_ref() else {
        return 0;
    };
    let Some(ds) = doc.data_sheet(src_id).or_else(|| doc.result_sheet(src_id).and_then(|rs| rs.analyzable_data.as_ref())) else {
        return 0;
    };
    match (&draft.kind, &ds.archetype) {
        (AnalysisKind::Multivariate(_), curvebook_doc::TableArchetype::Xy(xy)) => 1 + xy.data_sets.len(),
        _ => ds.archetype.column_count(),
    }
}

pub(super) fn apply_analyze_picker_intent(app: &mut UiApp, intent: AnalyzePickerIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        AnalyzePickerIntent::ClearSearch => {
            app.interaction.text_field_buffers.remove("analyze.search");
            app.canvas_dialogs.analyze.search_query.clear();
        }
        AnalyzePickerIntent::SetShowAll { show_all } => {
            app.canvas_dialogs.analyze.show_all_analyses = show_all;
        }
        AnalyzePickerIntent::SelectCatalogEntry { entry_id } => {
            app.canvas_dialogs.analyze.select_catalog_entry(&entry_id);
        }
        AnalyzePickerIntent::SetDoseResponseXScale { scale } => {
            app.canvas_dialogs.analyze.set_dose_response_x_scale(scale);
        }
        AnalyzePickerIntent::TogglePcaPredictor { col } => app.canvas_dialogs.analyze.toggle_pca_predictor(col),
        AnalyzePickerIntent::SetPcaPredictors { cols } => app.canvas_dialogs.analyze.set_pca_predictors(cols),
        AnalyzePickerIntent::SetPcrOutcome { col } => {
            app.canvas_dialogs.analyze.select_pcr_outcome(col).map_err(conflict)?;
        }
        AnalyzePickerIntent::SetMvRoleFilter { filter } => {
            app.canvas_dialogs.analyze.role_filter = filter;
        }
        AnalyzePickerIntent::ToggleMvVar { col } => {
            app.canvas_dialogs.analyze.toggle_variable(col);
            if let Some(src_id) = app.canvas_dialogs.analyze.source_sheet_id.clone()
                && let Some(ds) = app.session.document().resolve_source_data_sheet(&src_id).cloned()
            {
                app.canvas_dialogs.analyze.sync_km_default_multiplicity(&ds);
            }
        }
        AnalyzePickerIntent::SetOutlierMethod { method } => app.canvas_dialogs.analyze.outlier_method = method,
        AnalyzePickerIntent::StepOutlierParam { delta } => {
            let an = &mut app.canvas_dialogs.analyze;
            if an.outlier_method == "grubbs" {
                an.outlier_alpha = (an.outlier_alpha + delta).clamp_or_lo(0.001, 0.25);
            } else {
                an.outlier_fdr_q_percent = (an.outlier_fdr_q_percent + delta).clamp_or_lo(0.1, 20.0);
            }
        }
        AnalyzePickerIntent::ToggleOutlierIterative => {
            let an = &mut app.canvas_dialogs.analyze;
            if an.outlier_method == "grubbs" {
                an.outlier_iterative = !an.outlier_iterative;
            }
        }
        AnalyzePickerIntent::SetPValueStackMethod { method } => {
            app.canvas_dialogs.analyze.pvalue_stack_method = method;
        }
        AnalyzePickerIntent::SetPValueStackThreshold { threshold } => {
            app.canvas_dialogs.analyze.pvalue_stack_threshold = threshold.clamp_or_lo(0.001, 0.50);
        }
        AnalyzePickerIntent::SetPValueStackColumn { column } => {
            app.canvas_dialogs.analyze.pvalue_stack_column = column;
        }
        AnalyzePickerIntent::SetDuplicateChoice { choice } => {
            app.canvas_dialogs.analyze.duplicate_choice = choice;
            if choice == DuplicateChoice::ModifyExisting
                && app.canvas_dialogs.analyze.duplicate_target_id.is_none()
                && let ActiveDialog::DuplicateAnalysisPrompt { existing_result_ids, .. } = &app.canvas_dialogs.active_dialog
            {
                app.canvas_dialogs.analyze.duplicate_target_id = existing_result_ids.first().map(|id| id.as_str().to_owned());
            }
        }
        AnalyzePickerIntent::SetDuplicateTarget { target_id } => {
            app.canvas_dialogs.analyze.duplicate_target_id = Some(target_id);
            app.canvas_dialogs.analyze.duplicate_choice = DuplicateChoice::ModifyExisting;
        }
        AnalyzePickerIntent::SetEquationId { equation_id } => {
            app.canvas_dialogs.analyze.set_equation_id(equation_id);
        }
        AnalyzePickerIntent::ToggleFactorialThreeWay => {
            let gate = crate::modal_predicates::evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "analyze.factorial.three_way");
            if gate.enabled || app.canvas_dialogs.analyze.factorial_three_way {
                app.canvas_dialogs.analyze.factorial_three_way = !app.canvas_dialogs.analyze.factorial_three_way;
            }
        }
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

pub(super) fn apply_stat_params_intent(app: &mut UiApp, intent: StatParamsIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        StatParamsIntent::SetCustomTitle { title } => {
            app.canvas_dialogs.edit_params.set_custom_title(Some(title)).map_err(conflict)?;
        }
        StatParamsIntent::SetOneWayMethod { method } => set_one_way_method(app, &method)?,
        StatParamsIntent::SelectAllDatasets => {
            select_all_datasets(app);
            app.shell.canvas_dialogs.edit_params.sync_pending_km_default_multiplicity(app.session.document());
        }
        StatParamsIntent::ToggleDataset { idx } => toggle_dataset_index(app, idx),
        StatParamsIntent::ToggleSchematic => handle_schematic_toggle(app)?,
        StatParamsIntent::ToggleGeisserGreenhouse => handle_toggle_gg(app)?,
        StatParamsIntent::SetGeisserGreenhouse { enabled } => {
            app.shell.canvas_dialogs.edit_params.set_geisser_greenhouse(enabled).map_err(conflict)?;
        }
        StatParamsIntent::SetResidualCovariance { cov } => set_factorial_residual_cov(app, &cov)?,
        StatParamsIntent::SetMultiplicityMethod { slug } => set_multiplicity_method(app, &slug)?,
        StatParamsIntent::StepMultiplicityThreshold { delta } => step_multiplicity_threshold(app, delta),
        StatParamsIntent::SetCompareAgainstControl { enabled } => {
            if enabled {
                let valid = app.canvas_dialogs.edit_params.effective_analyzed_columns(app.document());
                if !valid.is_empty() && !valid.contains(&app.canvas_dialogs.edit_params.control_column) {
                    app.canvas_dialogs.edit_params.control_column = valid[0];
                }
            }
            app.canvas_dialogs.edit_params.set_compare_against_control(enabled);
        }
        StatParamsIntent::CycleControlColumn => handle_cycle_control_col(app)?,
        StatParamsIntent::SetCompareSelectedPairs { enabled } => {
            let cols = available_dataset_indices(app);
            app.canvas_dialogs.edit_params.set_compare_selected_pairs(enabled, &cols);
        }
        StatParamsIntent::ToggleSelectedPair { a, b } => {
            app.canvas_dialogs.edit_params.toggle_selected_pair(a, b);
        }
        StatParamsIntent::ToggleMultiplicityReportCi => handle_toggle_mult_ci(app),
        StatParamsIntent::ToggleEffectSizes => handle_toggle_effect_sizes(app),
        StatParamsIntent::SetPValueFormat { slug } => {
            let trimmed = slug.trim();
            let norm: String = trimmed.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
            let next = match norm.as_str() {
                "apa" => PValueFormat::Apa,
                "nejm" => PValueFormat::Nejm,
                "custom" => PValueFormat::new_custom(4, None),
                "fourdecimal" | "fourdecimals" | "default" | "standard" => PValueFormat::FourDecimal,
                _ if trimmed == "0.0001" => PValueFormat::FourDecimal,
                _ => return Err(conflict(format!("unknown P-value format `{slug}`"))),
            };
            app.canvas_dialogs.edit_params.set_p_value_format(next);
        }
        StatParamsIntent::StepPValueDigits { delta } => step_pvalue_digits(app, delta)?,
        StatParamsIntent::SetShowSignificanceStars { show } => {
            app.canvas_dialogs.edit_params.set_show_significance_stars(show);
        }
        StatParamsIntent::SetExperimentalUnit { unit } => {
            app.canvas_dialogs.edit_params.set_experimental_unit(unit).map_err(conflict)?;
        }
        StatParamsIntent::SetTargetEstimand { estimand } => {
            app.canvas_dialogs.edit_params.set_target_estimand(estimand).map_err(conflict)?;
        }
        StatParamsIntent::SetStudyIntent { intent } => {
            app.canvas_dialogs.edit_params.set_study_intent(intent);
        }
        StatParamsIntent::StepTwoGroupHypothetical { delta } => step_hypothetical_value(app, delta),
        StatParamsIntent::ToggleCorrAllPairs => {
            let next = !app.canvas_dialogs.edit_params.mv_corr.correlation_all_pairs;
            app.canvas_dialogs.edit_params.set_correlation_all_pairs(next);
        }
        StatParamsIntent::ToggleCorrHeatmap => {
            let gate = r7_correlation_heatmap_toggle(app.canvas_dialogs.edit_params.mv_corr.correlation_all_pairs);
            if !gate.enabled {
                return Err(conflict(gate.disabled_reason.unwrap_or_default()));
            }
            let next = !app.canvas_dialogs.edit_params.mv_corr.correlation_heatmap;
            app.canvas_dialogs.edit_params.set_correlation_heatmap(next).map_err(conflict)?;
        }
        StatParamsIntent::TogglePcaBiplot => {
            app.canvas_dialogs.edit_params.mv_corr.pca_biplot = !app.canvas_dialogs.edit_params.mv_corr.pca_biplot;
        }
        StatParamsIntent::ToggleClusteringDendrogram => {
            app.canvas_dialogs.edit_params.mv_corr.clustering_dendrogram = !app.canvas_dialogs.edit_params.mv_corr.clustering_dendrogram;
        }
        StatParamsIntent::ToggleCurveCalculusGraph => {
            app.canvas_dialogs.edit_params.mv_corr.curve_calculus_create_graph = !app.canvas_dialogs.edit_params.mv_corr.curve_calculus_create_graph;
        }
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

fn select_all_datasets(app: &mut UiApp) {
    let total = source_sheet_col_count(app);
    let pending_create = app.canvas_dialogs.edit_params.pending_create;
    let Some(spec) = &mut app.canvas_dialogs.edit_params.draft else {
        return;
    };
    let is_one_sample = matches!(&spec.kind, AnalysisKind::TwoGroupComparison(tg) if tg.method.is_one_sample());
    if is_one_sample {
        let prev_explicit_len = spec.selected_data_sets.len();
        spec.selected_data_sets = (0..total).collect();
        let alpha = spec.confidence_level.alpha();
        if pending_create
            && prev_explicit_len < 2
            && spec.selected_data_sets.len() >= 2
            && let AnalysisKind::TwoGroupComparison(tg) = &mut spec.kind
            && tg.multiplicity.method == MultiplicityMethod::None
        {
            tg.multiplicity = curvebook_doc::MultiplicitySpec::holm_default();
            tg.multiplicity.threshold = alpha;
        }
    } else {
        spec.selected_data_sets.clear();
    }
}

fn toggle_dataset_index(app: &mut UiApp, idx: usize) {
    let total = source_sheet_col_count(app).max(idx + 1);
    let pending_create = app.canvas_dialogs.edit_params.pending_create;
    let Some(spec) = &mut app.canvas_dialogs.edit_params.draft else {
        return;
    };
    let is_one_sample = matches!(&spec.kind, AnalysisKind::TwoGroupComparison(tg) if tg.method.is_one_sample());
    let prev_explicit_len = spec.selected_data_sets.len();
    if spec.selected_data_sets.is_empty() {
        if is_one_sample {
            // Legacy/unselected one-sample drafts treat an empty selection as column 0 only (SP4.3).
            if idx != 0 {
                spec.selected_data_sets = vec![0, idx];
                spec.selected_data_sets.sort_unstable();
            } else {
                spec.selected_data_sets = vec![0];
            }
        } else {
            spec.selected_data_sets = (0..total).filter(|&i| i != idx).collect();
        }
    } else if let Some(pos) = spec.selected_data_sets.iter().position(|&i| i == idx) {
        if spec.selected_data_sets.len() > 1 {
            let _ = spec.selected_data_sets.try_remove(pos);
        }
    } else {
        spec.selected_data_sets.push(idx);
        spec.selected_data_sets.sort_unstable();
        if !is_one_sample && spec.selected_data_sets.len() == total {
            spec.selected_data_sets.clear();
        }
    }
    let alpha = spec.confidence_level.alpha();
    if pending_create
        && prev_explicit_len < 2
        && spec.selected_data_sets.len() >= 2
        && let AnalysisKind::TwoGroupComparison(tg) = &mut spec.kind
        && tg.method.is_one_sample()
        && tg.multiplicity.method == MultiplicityMethod::None
    {
        tg.multiplicity = curvebook_doc::MultiplicitySpec::holm_default();
        tg.multiplicity.threshold = alpha;
    }
    let effective_cols = if spec.selected_data_sets.is_empty() { total } else { spec.selected_data_sets.len() };
    if let AnalysisKind::FactorialAnova(f) = &mut spec.kind
        && f.three_way
        && f.multifactor_columns.is_empty()
        && effective_cols != 4
    {
        f.set_three_way(false, false);
    }
    app.shell.canvas_dialogs.edit_params.sync_pending_km_default_multiplicity(app.session.document());
}

fn handle_schematic_toggle(app: &mut UiApp) -> Result<(), EngineError> {
    let Some(kind) = app.canvas_dialogs.edit_params.draft.as_ref().map(|d| d.kind.clone()) else {
        return Ok(());
    };
    match kind {
        AnalysisKind::OneWayAnova(_) | AnalysisKind::TwoGroupComparison(_) => {
            let next = !app.canvas_dialogs.edit_params.paired_or_matched;
            let src = app.canvas_dialogs.edit_params.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
            let sel = app.canvas_dialogs.edit_params.draft.as_ref().map_or(&[][..], |d| d.selected_data_sets.as_slice());
            if next && !crate::modal_predicates::r1_paired_or_matched_allowed_for_selection(app.document(), src, sel).enabled {
                let mode = &mut app.canvas_dialogs.edit_params.schematic_mode;
                *mode = if mode == "detail" { String::from("auto") } else { String::from("detail") };
                return Ok(());
            }
            app.canvas_dialogs.edit_params.set_paired_or_matched(next);
            Ok(())
        }
        AnalysisKind::FactorialAnova(f) => {
            if f.repeated_measures != RepeatedMeasuresDesign::None {
                let next = match f.residual_covariance {
                    ResidualCovariance::CompoundSymmetry => "unstructured",
                    ResidualCovariance::Unstructured => "ar1",
                    ResidualCovariance::Ar1 => "compound_symmetry",
                };
                return set_factorial_residual_cov(app, next);
            }
            let src = app.canvas_dialogs.edit_params.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
            let sel = app.canvas_dialogs.edit_params.draft.as_ref().map_or(&[][..], |d| d.selected_data_sets.as_slice());
            if !crate::modal_predicates::r1_paired_or_matched_allowed_for_selection(app.document(), src, sel).enabled {
                let mode = &mut app.canvas_dialogs.edit_params.schematic_mode;
                *mode = if mode == "detail" { String::from("auto") } else { String::from("detail") };
                return Ok(());
            }
            app.canvas_dialogs.edit_params.set_paired_or_matched(true);
            Ok(())
        }
        _ => {
            let mode = &mut app.canvas_dialogs.edit_params.schematic_mode;
            *mode = if mode == "detail" { String::from("auto") } else { String::from("detail") };
            Ok(())
        }
    }
}

fn set_one_way_method(app: &mut UiApp, method_name: &str) -> Result<(), EngineError> {
    app.shell.canvas_dialogs.edit_params.set_one_way_method_named(app.session.document(), method_name).map_err(conflict)
}

fn handle_toggle_gg(app: &mut UiApp) -> Result<(), EngineError> {
    app.shell.canvas_dialogs.edit_params.toggle_geisser_greenhouse_for_doc(app.session.document()).map_err(conflict)
}

fn set_factorial_residual_cov(app: &mut UiApp, raw: &str) -> Result<(), EngineError> {
    if !app.canvas_dialogs.edit_params.paired_or_matched {
        return Err(conflict(r1_sphericity_or_reml_control(false).disabled_reason.unwrap_or_default()));
    }
    let norm: String = raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let cov = match norm.as_str() {
        "compoundsymmetry" | "cs" | "randomintercept" => ResidualCovariance::CompoundSymmetry,
        "unstructured" | "un" | "general" => ResidualCovariance::Unstructured,
        "ar1" | "autoregressive" => ResidualCovariance::Ar1,
        _ => return Err(conflict(format!("unknown residual covariance structure `{raw}`"))),
    };
    app.canvas_dialogs.edit_params.set_residual_covariance(cov);
    Ok(())
}

fn set_multiplicity_method(app: &mut UiApp, raw: &str) -> Result<(), EngineError> {
    let method = parse_mult_method(raw, app.canvas_dialogs.edit_params.control_column)?;
    app.shell.canvas_dialogs.edit_params.set_multiplicity_method_for_doc(app.session.document(), method).map_err(conflict)
}

fn step_multiplicity_threshold(app: &mut UiApp, delta: f64) {
    let Some(spec) = &mut app.canvas_dialogs.edit_params.draft else {
        return;
    };
    let mut updated = spec.kind.clone();
    let mut changed = false;
    match &mut updated {
        AnalysisKind::TwoGroupComparison(t) if t.method.is_one_sample() => {
            t.multiplicity.threshold = (t.multiplicity.threshold + delta).clamp_or_lo(0.001, 0.50);
            changed = true;
        }
        AnalysisKind::OneWayAnova(a) => {
            a.multiplicity.threshold = (a.multiplicity.threshold + delta).clamp_or_lo(0.001, 0.50);
            changed = true;
        }
        AnalysisKind::Ancova(a) => {
            a.multiplicity.threshold = (a.multiplicity.threshold + delta).clamp_or_lo(0.001, 0.50);
            changed = true;
        }
        AnalysisKind::FactorialAnova(f) => {
            f.multiplicity.threshold = (f.multiplicity.threshold + delta).clamp_or_lo(0.001, 0.50);
            changed = true;
        }
        AnalysisKind::NestedComparison(n) => {
            n.multiplicity.threshold = (n.multiplicity.threshold + delta).clamp_or_lo(0.001, 0.50);
            changed = true;
        }
        AnalysisKind::MultipleRowTTests(m) => {
            m.multiplicity.threshold = (m.multiplicity.threshold + delta).clamp_or_lo(0.001, 0.50);
            changed = true;
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            multiplicity.threshold = (multiplicity.threshold + delta).clamp_or_lo(0.001, 0.50);
            changed = true;
        }
        AnalysisKind::PValueStack(ps) => {
            ps.threshold = (ps.threshold + delta).clamp_or_lo(0.001, 0.50);
            changed = true;
        }
        _ => {}
    }
    if changed {
        spec.update_kind(updated);
    }
}

fn handle_cycle_control_col(app: &mut UiApp) -> Result<(), EngineError> {
    let method = current_multiplicity(&app.canvas_dialogs.edit_params).map_or(MultiplicityMethod::None, |m| m.method);
    let gate = r3_control_column_picker(app.canvas_dialogs.edit_params.compare_against_control, method);
    if !gate.enabled {
        return Err(conflict(gate.disabled_reason.unwrap_or_default()));
    }
    let valid_cols = app.canvas_dialogs.edit_params.effective_analyzed_columns(app.document());
    let next = if valid_cols.is_empty() {
        let cols = source_sheet_col_count(app).max(2);
        (app.canvas_dialogs.edit_params.control_column + 1) % cols
    } else {
        let pos = valid_cols.iter().position(|&c| c == app.canvas_dialogs.edit_params.control_column);
        valid_cols[pos.map_or(0, |i| (i + 1) % valid_cols.len())]
    };
    app.canvas_dialogs.edit_params.set_control_column(next);
    Ok(())
}

fn handle_toggle_mult_ci(app: &mut UiApp) {
    let Some(spec) = &mut app.canvas_dialogs.edit_params.draft else {
        return;
    };
    let mut updated = spec.kind.clone();
    let changed = match &mut updated {
        AnalysisKind::OneWayAnova(a) => {
            a.multiplicity.report_confidence_intervals = !a.multiplicity.report_confidence_intervals;
            true
        }
        AnalysisKind::Ancova(a) => {
            a.multiplicity.report_confidence_intervals = !a.multiplicity.report_confidence_intervals;
            true
        }
        AnalysisKind::FactorialAnova(f) => {
            f.multiplicity.report_confidence_intervals = !f.multiplicity.report_confidence_intervals;
            true
        }
        AnalysisKind::NestedComparison(n) => {
            n.multiplicity.report_confidence_intervals = !n.multiplicity.report_confidence_intervals;
            true
        }
        AnalysisKind::MultipleRowTTests(m) => {
            m.multiplicity.report_confidence_intervals = !m.multiplicity.report_confidence_intervals;
            true
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            multiplicity.report_confidence_intervals = !multiplicity.report_confidence_intervals;
            true
        }
        _ => false,
    };
    if changed {
        spec.update_kind(updated);
    }
}

fn handle_toggle_effect_sizes(app: &mut UiApp) {
    let Some(spec) = &mut app.canvas_dialogs.edit_params.draft else {
        return;
    };
    let mut updated = spec.kind.clone();
    let changed = match &mut updated {
        AnalysisKind::OneWayAnova(a) => {
            a.compute_effect_sizes = !a.compute_effect_sizes;
            true
        }
        AnalysisKind::Ancova(a) => {
            a.compute_effect_sizes = !a.compute_effect_sizes;
            true
        }
        AnalysisKind::FactorialAnova(f) => {
            f.compute_effect_sizes = !f.compute_effect_sizes;
            true
        }
        AnalysisKind::TwoGroupComparison(t) => {
            t.compute_effect_sizes = !t.compute_effect_sizes;
            true
        }
        _ => false,
    };
    if changed {
        spec.update_kind(updated);
    }
}

fn step_pvalue_digits(app: &mut UiApp, delta: i32) -> Result<(), EngineError> {
    let Some(spec) = &app.canvas_dialogs.edit_params.draft else {
        return Ok(());
    };
    let gate = r9_pvalue_precision_spinner(&spec.p_value_format);
    if !gate.enabled {
        return Err(conflict(gate.disabled_reason.unwrap_or_default()));
    }
    let cur = match spec.p_value_format {
        PValueFormat::Custom { decimals, .. } => i32::from(decimals),
        _ => 4,
    };
    let next = u8::try_from((cur + delta).clamp_or_lo(1, 9)).unwrap_or(4);
    app.canvas_dialogs.edit_params.set_p_value_decimals(next).map_err(conflict)
}

fn step_hypothetical_value(app: &mut UiApp, delta: f64) {
    let Some(spec) = &mut app.canvas_dialogs.edit_params.draft else {
        return;
    };
    let mut updated = spec.kind.clone();
    let changed = match &mut updated {
        AnalysisKind::TwoGroupComparison(t) => match &mut t.method {
            TwoGroupMethod::OneSampleT { hypothetical } | TwoGroupMethod::OneSampleWilcoxon { hypothetical } => {
                *hypothetical += delta;
                true
            }
            TwoGroupMethod::OneSampleRatioT { hypothetical } => {
                let cand = *hypothetical + delta;
                *hypothetical = if cand > 0.0 && cand.is_finite() {
                    cand
                } else if delta < 0.0 {
                    (*hypothetical * 0.5).max(1e-6)
                } else {
                    1.0
                };
                true
            }
            _ => false,
        },
        AnalysisKind::DescriptiveStats(d) => {
            d.hypothetical_value = Some(d.hypothetical_value.unwrap_or(0.0) + delta);
            true
        }
        _ => false,
    };
    if changed {
        spec.update_kind(updated);
    }
}

fn parse_mult_method(raw: &str, ctrl: usize) -> Result<MultiplicityMethod, EngineError> {
    match raw {
        "none" => Ok(MultiplicityMethod::None),
        "tukey" => Ok(MultiplicityMethod::TukeyHsd),
        "dunnett" => Ok(MultiplicityMethod::Dunnett { control_column: ctrl }),
        "sidak" => Ok(MultiplicityMethod::Sidak),
        "bonferroni" => Ok(MultiplicityMethod::Bonferroni),
        "holm" | "holm_bonferroni" => Ok(MultiplicityMethod::HolmBonferroni),
        "hochberg" => Ok(MultiplicityMethod::Hochberg),
        "hommel" => Ok(MultiplicityMethod::Hommel),
        "holm_sidak" => Ok(MultiplicityMethod::HolmSidak),
        "dunnett_t3" => Ok(MultiplicityMethod::DunnettT3),
        "games_howell" => Ok(MultiplicityMethod::GamesHowell),
        "tamhane_t2" => Ok(MultiplicityMethod::TamhaneT2),
        "dunn" => Ok(MultiplicityMethod::DunnRankSum),
        "linear_trend" => Ok(MultiplicityMethod::LinearTrend),
        "bh" => Ok(MultiplicityMethod::BenjaminiHochbergFdr),
        "by" => Ok(MultiplicityMethod::BenjaminiYekutieliFdr),
        "bky" => Ok(MultiplicityMethod::TwoStageBkyFdr),
        "newman_keuls" => Ok(MultiplicityMethod::NewmanKeuls),
        "duncan" => Ok(MultiplicityMethod::Duncan),
        "fisher_lsd" => Ok(MultiplicityMethod::FisherLsd),
        "scheffe" => Ok(MultiplicityMethod::Scheffe),
        _ => Err(conflict(format!("unknown multiplicity `{raw}`"))),
    }
}

fn available_dataset_indices(app: &UiApp) -> Vec<usize> {
    let valid = app.canvas_dialogs.edit_params.effective_analyzed_columns(app.document());
    if !valid.is_empty() {
        return valid;
    }
    let total = source_sheet_col_count(app);
    let selected = app.canvas_dialogs.edit_params.draft.as_ref().map(|d| d.selected_data_sets.as_slice()).unwrap_or(&[]);
    if selected.is_empty() { (0..total).collect() } else { selected.iter().copied().filter(|&i| i < total).collect() }
}

fn current_multiplicity(ep: &EditAnalysisParametersState) -> Option<curvebook_doc::MultiplicitySpec> {
    let spec = ep.draft.as_ref()?;
    match &spec.kind {
        AnalysisKind::OneWayAnova(a) => Some(a.multiplicity.clone()),
        AnalysisKind::Ancova(a) => Some(a.multiplicity.clone()),
        AnalysisKind::FactorialAnova(f) => Some(f.multiplicity.clone()),
        AnalysisKind::NestedComparison(n) => Some(n.multiplicity.clone()),
        AnalysisKind::MultipleRowTTests(m) => Some(m.multiplicity.clone()),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{
        AnalysisSpec, AncovaSpec, Cell, DataSheet, MultipleVariablesTable, MultivariateSpec, ProjectDocument, SubcolumnMode, TableArchetype,
        VariableRole, XyTable,
    };
    use curvebook_engine::Session;

    #[test]
    fn xy_multivariate_dataset_toggle_counts_x_plus_y_and_mv_ancova_uses_level_indices() {
        let mut doc = ProjectDocument::new("Intents").expect("doc");
        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).expect("xy");
        xy.x_title = String::from("Dose");
        xy.data_sets[0].title = String::from("WT");
        xy.data_sets[1].title = String::from("KO");
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("ds")).expect("add xy");

        let mut mv = MultipleVariablesTable::new(5, 4).expect("mv");
        mv.variables[1].role = VariableRole::Categorical;
        for (r, lvl) in ["WT", "WT", "KO", "KO"].into_iter().enumerate() {
            mv.variables[1].cells[r] = Cell::text(lvl);
            mv.variables[2].cells[r] = Cell::number((r + 1) as f64);
            mv.variables[3].cells[r] = Cell::number((r + 10) as f64);
        }
        doc.add_data_sheet(DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add mv");

        let mut app = UiApp::from_session(Session::from_document(doc));

        // 1. XY CorrelationMatrix: 3 selectable columns (0=Dose, 1=WT, 2=KO).
        let corr_spec = AnalysisSpec::new(
            "res-corr",
            "xy-1",
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method: curvebook_doc::CorrelationMethod::Pearson }),
        )
        .expect("corr");
        app.canvas_dialogs.edit_params.open_for_pending_create(corr_spec, None);
        apply_stat_params_intent(&mut app, StatParamsIntent::ToggleDataset { idx: 0 }).expect("uncheck X");
        assert_eq!(
            app.canvas_dialogs.edit_params.draft.as_ref().unwrap().selected_data_sets,
            vec![1, 2],
            "unchecking X must keep both Y0 (1) and Y1 (2)"
        );
        apply_stat_params_intent(&mut app, StatParamsIntent::ToggleDataset { idx: 0 }).expect("recheck X");
        assert!(app.canvas_dialogs.edit_params.draft.as_ref().unwrap().selected_data_sets.is_empty(), "rechecking all 3 columns must clear to All");

        // 2. MV ANCOVA with selected_data_sets = [2, 3, 4] and 2-level group_column = 1.
        let mut anc_spec = AnalysisSpec::new(
            "res-anc",
            "mv-1",
            AnalysisKind::Ancova(AncovaSpec { response_column: 3, group_column: 1, covariate_columns: vec![2], ..AncovaSpec::default() }),
        )
        .expect("anc");
        anc_spec.selected_data_sets = vec![2, 3, 4];
        app.canvas_dialogs.edit_params.open_for_pending_create(anc_spec, None);

        apply_stat_params_intent(&mut app, StatParamsIntent::SetCompareSelectedPairs { enabled: true }).expect("selected pairs");
        let AnalysisKind::Ancova(anc) = &app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind else { panic!("ancova") };
        assert_eq!(anc.multiplicity.selected_pairs, Some(vec![(0, 1)]), "MV ANCOVA selected_pairs must seed level indices (0, 1), not table columns");

        apply_stat_params_intent(&mut app, StatParamsIntent::SetCompareAgainstControl { enabled: true }).expect("vs control");
        assert_eq!(app.canvas_dialogs.edit_params.control_column, 0);
        apply_stat_params_intent(&mut app, StatParamsIntent::CycleControlColumn).expect("cycle 1");
        assert_eq!(app.canvas_dialogs.edit_params.control_column, 1);
        apply_stat_params_intent(&mut app, StatParamsIntent::CycleControlColumn).expect("cycle wrap");
        assert_eq!(app.canvas_dialogs.edit_params.control_column, 0, "CycleControlColumn must wrap over 2 levels, not 5 table columns");
    }
}
