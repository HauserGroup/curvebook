use super::super::test_harness::EguiUnitHarness;
use super::model_formula::build_live_symbolic_formula;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, DataSheet, FactorialAnovaSpec, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype, VariableRole,
};

fn make_mv_doc(titles: &[&str]) -> (ProjectDocument, SheetId) {
    let mut doc = ProjectDocument::new("Formula Test").unwrap();
    let mv_id = SheetId::try_new("mv-1").unwrap();
    let mut mv = MultipleVariablesTable::new(titles.len(), 2).unwrap();
    for (i, t) in titles.iter().enumerate() {
        mv.variables[i].title = (*t).to_owned();
        mv.variables[i].role = if i == 0 { VariableRole::Continuous } else { VariableRole::Categorical };
    }
    let ds = DataSheet::new(mv_id.clone(), "MV", TableArchetype::MultipleVariables(mv)).unwrap();
    doc.data_sheets.push(ds);
    (doc, mv_id)
}

fn factorial_formula(doc: &ProjectDocument, mv_id: &SheetId, factors: Vec<usize>, order: usize) -> String {
    let fac = FactorialAnovaSpec { response_column: Some(0), multifactor_columns: factors, max_interaction_order: order, ..Default::default() };
    let spec = AnalysisSpec::new("res-fac", mv_id.clone(), AnalysisKind::FactorialAnova(fac)).unwrap();
    build_live_symbolic_formula(&spec, doc).unwrap()
}

#[test]
fn live_formula_generates_all_k_subsets_in_lexicographic_order() {
    let (doc, mv_id) = make_mv_doc(&["Y", "A", "B", "C", "D"]);

    assert_eq!(factorial_formula(&doc, &mv_id, vec![1, 2, 3], 1), "Y ~ A + B + C");
    assert_eq!(factorial_formula(&doc, &mv_id, vec![1, 2, 3], 2), "Y ~ A + B + C + A:B + A:C + B:C");
    assert_eq!(factorial_formula(&doc, &mv_id, vec![1, 2, 3], 3), "Y ~ A + B + C + A:B + A:C + B:C + A:B:C");
    assert_eq!(factorial_formula(&doc, &mv_id, vec![1, 2, 3, 4], 2), "Y ~ A + B + C + D + A:B + A:C + A:D + B:C + B:D + C:D");
    assert_eq!(
        factorial_formula(&doc, &mv_id, vec![1, 2, 3, 4], 3),
        "Y ~ A + B + C + D + A:B + A:C + A:D + B:C + B:D + C:D + A:B:C + A:B:D + A:C:D + B:C:D"
    );
    assert_eq!(
        factorial_formula(&doc, &mv_id, vec![1, 2, 3, 4], 5),
        "Y ~ A + B + C + D + A:B + A:C + A:D + B:C + B:D + C:D + A:B:C + A:B:D + A:C:D + B:C:D + A:B:C:D"
    );
}

#[test]
fn auc_invalid_fixed_baseline_error_renders_once() {
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{AreaUnderCurveSpec, AucBaseline, SubcolumnMode, XyTable};

    let mut doc = ProjectDocument::new("AUC Err Test").unwrap();
    let xy = DataSheet::new("xy-1", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).unwrap())).unwrap();
    doc.add_data_sheet(xy).unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let mut spec = AnalysisSpec::new(
        "res-auc",
        "xy-1",
        AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec { baseline: AucBaseline::Fixed { value: 1.0 }, ..Default::default() }),
    )
    .unwrap();
    spec.selected_data_sets = vec![0];
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-auc") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec), ..Default::default() };

    let h = EguiUnitHarness::new(1024.0, 900.0);
    let mut state = StatsModalsEguiState::default();
    let out0 = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });

    let field_entry = out0
        .meta
        .entries
        .iter()
        .find(|e| e.widget_id == "edit.auc.baseline.value")
        .expect("edit.auc.baseline.value must render on Fixed baseline")
        .clone();
    h.set_temp_text(field_entry.egui_id, "abc");
    let _ = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });

    let err_msg =
        state.numeric_field_errors.get("edit.auc.baseline.value").expect("invalid baseline text must populate numeric_field_errors").clone();

    // Render one settled frame and confirm the error text appears once, not twice.
    let out = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });
    let err_count = out.count_text(&err_msg);
    assert_eq!(err_count, 1, "AUC fixed baseline error must render once, got {err_count} (err={err_msg:?})");
}

#[test]
fn randomize_groups_high_weights_with_permuted_block_never_panics_or_collapses() {
    use super::super::{FrameInspectMeta, UiIntent};
    use super::{StatsModalsEguiState, render_dialogs_r9_modal};
    use crate::dialogs_canvas::{ActiveDialog, RandomizationSchemeKind, RandomizeGroupsDialogState};

    let mut rg = RandomizeGroupsDialogState::default();
    rg.set_groups_from_str("Control:50, Treatment:50").unwrap();
    rg.subject_count = 200;
    rg.scheme = RandomizationSchemeKind::CompleteBalanced;
    rg.block_sizes = vec![];

    let mut app = crate::UiApp::new();
    app.canvas_dialogs.active_dialog = ActiveDialog::RandomizeGroups;
    app.canvas_dialogs.randomize_groups = rg;

    let h = EguiUnitHarness::new(1024.0, 768.0);
    let mut state = StatsModalsEguiState::default();
    let mut meta = FrameInspectMeta::default();
    for step in 1..=2 {
        meta = h
            .run_with_input(h.raw_input_at(step as f64, Vec::new()), |ui, tokens, m, intents| {
                let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, tokens, m, intents);
            })
            .meta;
    }

    // Click Permuted block radio to initialize block_sizes from w_sum = 100.
    let block_rect = meta.entries.iter().find(|e| e.widget_id == "rand_groups.sch.block").expect("block radio").clipped_rect;
    let pos = block_rect.center();
    let down = h.run_with_input(h.pointer_button_input(pos, true, 3.0), |ui, tokens, m, intents| {
        let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, tokens, m, intents);
    });
    let up = h.run_with_input(h.pointer_button_input(pos, false, 3.1), |ui, tokens, m, intents| {
        let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, tokens, m, intents);
    });
    let updated = down
        .intents
        .intents()
        .iter()
        .chain(up.intents.intents())
        .find_map(|i| match i {
            UiIntent::UpdateRandomizeGroupsState(st) => Some(st.as_ref()),
            _ => None,
        })
        .expect("block toggle emits state update");
    assert_eq!(updated.block_sizes, vec![100]);

    // Stepping `+` from 100 must keep >= 100 and never collapse or panic.
    app.canvas_dialogs.randomize_groups = updated.clone();
    let mut meta2 = FrameInspectMeta::default();
    for step in 4..=5 {
        meta2 = h
            .run_with_input(h.raw_input_at(step as f64, Vec::new()), |ui, tokens, m, intents| {
                let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, tokens, m, intents);
            })
            .meta;
    }
    let plus_pos = meta2.entries.iter().find(|e| e.widget_id == "rand_groups.block.inc").expect("block inc").clipped_rect.center();
    let mut step_intents = Vec::new();
    for (idx, down_flag) in [true, false].into_iter().enumerate() {
        let res = h.run_with_input(h.pointer_button_input(plus_pos, down_flag, 6.0 + (idx as f64) * 0.1), |ui, tokens, m, intents| {
            let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, tokens, m, intents);
        });
        step_intents.extend(res.intents.intents().iter().cloned());
    }
    if let Some(UiIntent::UpdateRandomizeGroupsState(stepped)) = step_intents.iter().rfind(|i| matches!(i, UiIntent::UpdateRandomizeGroupsState(_))) {
        assert!(stepped.block_sizes[0] >= 100 && stepped.block_sizes[0].is_multiple_of(100));
    }
}

#[test]
fn analyze_picker_search_aliases_all_resolve_in_catalog() {
    use super::analyze_picker::{SEARCH_ALIAS_RULES, search_alias_entry_ids};
    use crate::dialogs_canvas::ANALYSIS_CATALOG;

    for &(triggers, ids) in SEARCH_ALIAS_RULES {
        assert!(!triggers.is_empty(), "alias rule must have at least one trigger");
        assert!(!ids.is_empty(), "alias rule must map to at least one catalog ID");
        for &id in ids {
            assert!(ANALYSIS_CATALOG.iter().any(|item| item.id == id), "search alias ID `{id}` must exist in ANALYSIS_CATALOG");
        }
        for &trigger in triggers {
            assert_eq!(search_alias_entry_ids(trigger), ids, "trigger `{trigger}` must resolve to {ids:?}");
        }
    }
    assert_eq!(search_alias_entry_ids("kaplan-meier"), &["stats.survival_km", "stats.survival_cox"]);
    assert_eq!(search_alias_entry_ids("t-test"), &["stats.two_group"]);
    assert_eq!(search_alias_entry_ids("ec50"), &["fit.nonlinear"]);
}

#[test]
fn roc_prespecified_cutpoint_renders_validation_error_when_invalid() {
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{ColumnDesignHint, ColumnTable, RocSpec};

    let mut doc = ProjectDocument::new("ROC Cutpoint Err").unwrap();
    let col =
        DataSheet::new("col-1", "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap())).unwrap();
    doc.add_data_sheet(col).unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let spec = AnalysisSpec::new("res-roc", "col-1", AnalysisKind::RocCurve(RocSpec::default())).unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-roc") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec), ..Default::default() };

    let h = EguiUnitHarness::new(1024.0, 900.0);
    let mut state = StatsModalsEguiState::default();
    let _ = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });

    state.numeric_field_errors.insert(String::from("edit.roc.prespecified_cutpoint"), String::from("Enter a finite cutpoint"));
    let out1 = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });
    assert!(
        out1.count_text("Enter a finite cutpoint") > 0,
        "ROC prespecified cutpoint error text must render when numeric_field_errors is populated"
    );
}

#[test]
fn linear_regression_drafts_format_with_comma_decimal_locale() {
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{LinearRegressionSpec, SubcolumnMode, XyTable};

    let mut doc = ProjectDocument::new("LinReg Locale").unwrap();
    let xy = DataSheet::new("xy-1", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).unwrap())).unwrap();
    doc.add_data_sheet(xy).unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.locale = String::from("de");
    app.locale_preset = crate::i18n::LocalePreset::for_locale("de");
    let lin = LinearRegressionSpec {
        x_range_filter: Some((Some(0.5), Some(12.25))),
        plot_x_min: Some(-1.5),
        plot_x_max: Some(15.75),
        ..Default::default()
    };
    let spec = AnalysisSpec::new("res-lin", "xy-1", AnalysisKind::LinearRegression(lin)).unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-lin") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec), ..Default::default() };

    let h = EguiUnitHarness::new(1024.0, 900.0);
    let mut state = StatsModalsEguiState::default();
    let _ = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });

    assert_eq!(state.lin_x_min_draft, "0,5");
    assert_eq!(state.lin_x_max_draft, "12,25");
    assert_eq!(state.lin_plot_min_draft, "-1,5");
    assert_eq!(state.lin_plot_max_draft, "15,75");
}

#[test]
fn analyze_picker_enter_while_search_focused_does_not_submit_modal() {
    use super::super::UiIntent;
    use super::{StatsModalsEguiState, render_analyze_sheet_modal};
    use crate::dialogs_canvas::ActiveDialog;
    use curvebook_doc::{ColumnDesignHint, ColumnTable};

    let mut doc = ProjectDocument::new("Analyze Enter Guard").unwrap();
    let col =
        DataSheet::new("col-1", "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap())).unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document({
        doc.add_data_sheet(col.clone()).unwrap();
        doc
    }));
    app.canvas_dialogs.analyze.open_for_data_sheet(&col);
    app.canvas_dialogs.active_dialog = ActiveDialog::AnalyzeSheet { source_sheet_id: SheetId::new("col-1") };

    let h = EguiUnitHarness::new(1024.0, 768.0);
    let mut state = StatsModalsEguiState::default();
    // First pass focuses `analyze.search`.
    let _ = h.run(|ui, tokens, meta, intents| {
        let _ = render_analyze_sheet_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });
    assert!(h.ctx.egui_wants_keyboard_input(), "analyze.search should hold keyboard focus after initial open");

    // Pressing Enter while search input has focus must NOT submit the dialog.
    let mut raw_enter = h.raw_input();
    raw_enter.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let out1 = h.run_with_input(raw_enter, |ui, tokens, meta, intents| {
        let _ = render_analyze_sheet_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });
    assert!(
        !out1.intents.intents().iter().any(|i| matches!(i, UiIntent::DialogButtonAction { action } if action == "ok")),
        "Enter while typing in analyze.search must not prematurely submit Analyze modal"
    );
}

#[test]
fn simple_logistic_plot_bounds_have_labels_and_linear_range_validates_inline() {
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{LinearRegressionSpec, SimpleLogisticSpec, SubcolumnMode, XyTable};

    let mut doc = ProjectDocument::new("Regression Labels & Bounds").unwrap();
    let xy = DataSheet::new("xy-1", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).unwrap())).unwrap();
    doc.add_data_sheet(xy).unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let sl = SimpleLogisticSpec { plot_x_min: Some(0.0), plot_x_max: Some(10.0), ..Default::default() };
    let spec = AnalysisSpec::new("res-sl", "xy-1", AnalysisKind::SimpleLogisticRegression(sl)).unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-sl") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec), ..Default::default() };

    let h = EguiUnitHarness::new(1024.0, 900.0);
    let mut state = StatsModalsEguiState::default();
    let out = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });
    for wid in ["edit.sl.plot_x_min", "edit.sl.plot_x_max"] {
        let entry = out.meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("expected `{wid}`"));
        assert!(!entry.label.trim().is_empty(), "`{wid}` must expose a non-empty localized label");
    }

    // Linear regression Range & Curve inline validation blocks OK when x_min > x_max.
    let lin = LinearRegressionSpec { x_range_filter: Some((Some(10.0), Some(2.0))), ..Default::default() };
    let lin_spec = AnalysisSpec::new("res-lin", "xy-1", AnalysisKind::LinearRegression(lin)).unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-lin") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(lin_spec), active_tab: String::from("range"), ..Default::default() };
    let mut lin_state = StatsModalsEguiState { active_tab: String::from("range"), ..Default::default() };
    let out2 = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut lin_state, tokens, meta, intents);
    });
    assert!(lin_state.numeric_field_errors.contains_key("fit.lr.range.input.x_order"), "inverted X bounds must set inline validation error");
    assert!(out2.meta.find_by_widget_id("fit.lr.range.input.x_order.error").is_some(), "inverted X bounds error alert must be recorded");
}

#[test]
fn two_group_exposes_yuen_and_shift_function_and_omits_duplicate_rm_tab() {
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{ColumnDesignHint, ColumnTable, TwoGroupSpec};

    let mut doc = ProjectDocument::new("TwoGroup").unwrap();
    let col =
        DataSheet::new("col-1", "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).unwrap())).unwrap();
    doc.add_data_sheet(col).unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let spec = AnalysisSpec::new("res-tg", "col-1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-tg") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec), ..Default::default() };

    let h = EguiUnitHarness::new(1024.0, 900.0);
    let mut state = StatsModalsEguiState::default();
    let _ = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });

    state.two_group_more_methods_open = true;
    let out1 = h.run(|ui, tokens, meta, intents| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, tokens, meta, intents);
    });

    assert!(out1.meta.find_by_widget_id("edit.tab.repeated_measures").is_none(), "TwoGroup must not duplicate Repeated Measures tab");
    for wid in ["edit.tg.yuen_t", "edit.tg.paired_yuen_t", "edit.tg.shift_function"] {
        assert!(out1.meta.find_by_widget_id(wid).is_some(), "TwoGroup More methods must expose `{wid}`");
    }
}

#[test]
fn power_studio_exposes_accesskit_grids_and_target_power_disable() {
    use super::super::FrameInspectMeta;
    use super::super::power_studio::{PowerResultsSubTab, PowerStudioEguiState, render_power_studio_modal};
    use crate::dialogs_canvas::ActiveDialog;
    use curvebook_doc::{ColumnDesignHint, ColumnTable};
    use curvebook_stats::power::PowerSolveTarget;

    let mut doc = ProjectDocument::new("Power Studio A11y").unwrap();
    let col =
        DataSheet::new("col-1", "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap())).unwrap();
    doc.add_data_sheet(col).unwrap();

    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let h = EguiUnitHarness::new(1024.0, 768.0);
    h.ctx.enable_accesskit();

    // Power Studio: Target Power disabled when solving for Power, and SensitivityMatrix emits Grid/Row/Cell.
    app.canvas_dialogs.power_wizard = crate::power_wizard::PowerWizardState::default();
    app.canvas_dialogs.power_wizard.standardized_effect = Some(0.80);
    app.canvas_dialogs.power_wizard.solve_target = PowerSolveTarget::Power;
    app.canvas_dialogs.power_wizard.stage = crate::power_wizard::PowerWizardStage::SignificanceAndSolve;
    let _ = app.canvas_dialogs.power_wizard.recalculate();
    app.canvas_dialogs.active_dialog = ActiveDialog::PowerAndSampleSize;
    let mut pw_state = PowerStudioEguiState::default();
    let mut pw_meta = FrameInspectMeta::default();
    for _ in 0..2 {
        pw_meta = h
            .run(|ui, tokens, meta, intents| {
                let _ = render_power_studio_modal(ui.ctx(), &app, &mut pw_state, tokens, meta, intents);
            })
            .meta;
    }
    let slider = pw_meta.find_by_widget_id("power.stage3.power_slider").expect("power.stage3.power_slider");
    assert!(!slider.enabled, "Target Power slider must be disabled when solving for Power");
    assert!(slider.disabled_reason.is_some(), "Disabled Target Power slider must explain why");

    app.canvas_dialogs.power_wizard.stage = crate::power_wizard::PowerWizardStage::Results;
    pw_state.results_tab = PowerResultsSubTab::SensitivityMatrix;
    let mut pw_update = None;
    for _ in 0..3 {
        pw_update = h
            .run(|ui, tokens, meta, intents| {
                let _ = render_power_studio_modal(ui.ctx(), &app, &mut pw_state, tokens, meta, intents);
            })
            .accesskit_update;
    }
    let pw_update = pw_update.expect("Power Sensitivity AccessKit update");
    assert!(pw_update.nodes.iter().any(|(_, n)| n.role() == egui::accesskit::Role::Grid), "SensitivityMatrix must emit AccessKit Grid role");
    assert!(
        pw_update.nodes.iter().any(|(_, n)| n.role() == egui::accesskit::Role::Cell && n.row_index().is_some() && n.column_index().is_some()),
        "SensitivityMatrix must emit AccessKit Cell role with row/column indices"
    );
}

#[test]
fn power_studio_exposes_unequal_allocation_readout_validation_and_reopen_roundtrip() {
    use super::super::FrameInspectMeta;
    use super::super::power_studio::{PowerStudioEguiState, render_power_studio_modal};
    use crate::dialogs_canvas::ActiveDialog;
    use crate::power_wizard::{PowerEffectInputMode, PowerWizardStage, PowerWizardState};
    use curvebook_stats::power::PowerTestFamily;

    let doc = ProjectDocument::new("Power Unequal Alloc").unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let h = EguiUnitHarness::new(1024.0, 768.0);
    h.ctx.enable_accesskit();

    let mut pw = PowerWizardState::default();
    pw.family = PowerTestFamily::TwoSampleUnpairedT;
    pw.effect_mode = PowerEffectInputMode::MeansAndSd;
    pw.mean_diff = Some(5.0);
    pw.sd = Some(10.0);
    pw.sd_group2 = None;
    pw.allocation_ratio = 2.0;
    pw.alpha = 0.05;
    pw.target_power = 0.80;
    pw.stage = PowerWizardStage::ExperimentDesign;
    let res = pw.recalculate().expect("recalculate pooled-SD unequal allocation");
    assert_eq!((res.n_per_group, res.n_group2, res.total_n), (48, Some(96), 144));

    // Reopen round-trip preserves allocation ratio, single pooled SD, and computed arm sizes.
    let spec = pw.to_doc_spec(None);
    let mut reopened = PowerWizardState::default();
    reopened.sync_from_doc_spec(&spec);
    let reopened_res = reopened.recalculate().expect("reopened power calculation");
    assert_eq!((reopened_res.n_per_group, reopened_res.n_group2, reopened_res.total_n), (48, Some(96), 144));
    assert_eq!(reopened.allocation_ratio, 2.0);
    assert_eq!(reopened.sd, Some(10.0));
    assert_eq!(reopened.sd_group2, None);

    app.canvas_dialogs.power_wizard = pw;
    app.canvas_dialogs.active_dialog = ActiveDialog::PowerAndSampleSize;
    let mut pw_state = PowerStudioEguiState::default();
    let mut pw_meta = FrameInspectMeta::default();
    let mut ak = None;
    for _ in 0..2 {
        let out = h.run(|ui, tokens, meta, intents| {
            let _ = render_power_studio_modal(ui.ctx(), &app, &mut pw_state, tokens, meta, intents);
        });
        pw_meta = out.meta;
        ak = out.accesskit_update;
    }

    let ratio_entry = pw_meta.find_by_widget_id("power.design.allocation_ratio").expect("allocation ratio textbox");
    assert_eq!(ratio_entry.role, "textbox");
    assert_eq!(ratio_entry.label, "Allocation ratio (n₂/n₁)");
    let n1_entry = pw_meta.find_by_widget_id("power.readout.n_group1").expect("n1 readout");
    assert_eq!(n1_entry.label, "Group 1 (n₁)");
    assert_eq!(n1_entry.value, Some(serde_json::json!("48")));
    let n2_entry = pw_meta.find_by_widget_id("power.readout.n_group2").expect("n2 readout");
    assert_eq!(n2_entry.label, "Group 2 (n₂)");
    assert_eq!(n2_entry.value, Some(serde_json::json!("96")));
    let total_entry = pw_meta.find_by_widget_id("power.readout.total_n").expect("total readout");
    assert_eq!(total_entry.value, Some(serde_json::json!("144")));
    let nodes = ak.expect("AccessKit update").nodes;
    let label_texts: Vec<&str> = nodes.iter().filter_map(|(_, n)| n.label()).collect();
    assert!(label_texts.contains(&"Group 1 (n₁): 48"), "missing n1 AccessKit label in {label_texts:?}");
    assert!(label_texts.contains(&"Group 2 (n₂): 96"), "missing n2 AccessKit label in {label_texts:?}");
    assert!(label_texts.contains(&"Total Sample Size: 144"), "missing total AccessKit label in {label_texts:?}");

    // Invalid allocation ratio text records a field error, preserves prior valid ratio, and disables Next / Calculate.
    let preset = app.locale_preset.clone();
    for bad in ["0", "-2", "NaN", "inf", ""] {
        let err = super::super::power_studio::apply_typed_allocation_ratio(&mut app.canvas_dialogs.power_wizard, bad, &preset);
        assert!(err.is_err(), "expected validation error for `{bad}`");
        assert_eq!(app.canvas_dialogs.power_wizard.allocation_ratio, 2.0, "rejected `{bad}` must not overwrite valid ratio");
    }
    let last_err = super::super::power_studio::apply_typed_allocation_ratio(&mut app.canvas_dialogs.power_wizard, "0", &preset).unwrap_err();
    pw_state.effect_input_errors.insert("power.design.allocation_ratio".to_owned(), last_err);
    let err_out = h.run(|ui, tokens, meta, intents| {
        let _ = render_power_studio_modal(ui.ctx(), &app, &mut pw_state, tokens, meta, intents);
    });
    assert!(!err_out.meta.find_by_widget_id("modal.next").expect("modal.next").enabled, "Next must be disabled on invalid allocation ratio");
    assert!(
        !err_out.meta.find_by_widget_id("power.compute_defaults").expect("power.compute_defaults").enabled,
        "Calculate must be disabled on invalid allocation ratio"
    );
    assert!(err_out.meta.find_by_widget_id("power.design.allocation_ratio.error").is_some(), "inline error must render below allocation ratio");

    // Narrative protocol wording must state n1 and n2 separately across all 3 solve targets when unequal.
    for target in [
        curvebook_stats::power::PowerSolveTarget::SampleSize,
        curvebook_stats::power::PowerSolveTarget::Power,
        curvebook_stats::power::PowerSolveTarget::DetectableEffect,
    ] {
        let mut pw = app.canvas_dialogs.power_wizard.clone();
        pw.solve_target = target;
        let res = pw.recalculate().expect("recalculate unequal plan").clone();
        let text = super::super::power_studio::build_narrative_paragraph(&pw, &res);
        assert!(
            text.contains(&format!("{} in group 1 and {} in group 2 (total N = {})", res.n_per_group, res.n_group2.unwrap(), res.total_n)),
            "expected unequal group phrasing for {target:?}, got: {text}"
        );
        assert!(!text.contains("per group"), "must not print 'per group' for unequal allocation {target:?}: {text}");
    }
}

#[test]
fn retarget_picker_table_structure_summary_spells_out_dimensions_and_localizes() {
    use super::analyze_picker::{format_retarget_candidate_label, format_table_structure_summary};
    use curvebook_doc::{ColumnDesignHint, ColumnTable, GroupedTable, NestedTable, SubcolumnMode, TableKind, XyTable};

    let mut doc = ProjectDocument::new("Picker Dims").unwrap();
    let xy_rep =
        DataSheet::new("xy-rep", "Dose response", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(3), 7, 20).unwrap())).unwrap();
    let xy_sd = DataSheet::new("xy-sd", "Summary curve", TableArchetype::Xy(XyTable::new(SubcolumnMode::MeanSd, 7, 20).unwrap())).unwrap();
    let col_tbl =
        DataSheet::new("col-1", "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 7, 20).unwrap())).unwrap();
    let grp_tbl =
        DataSheet::new("grp-1", "Factorial", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 10).unwrap())).unwrap();
    let nested_tbl = DataSheet::new("nes-1", "Nested", TableArchetype::Nested(NestedTable::new(3, 4, 8).unwrap())).unwrap();

    assert_eq!(format_table_structure_summary(&xy_rep, "en"), "XY table \u{00b7} 20 rows, 7 data sets, 3 replicates");
    assert_eq!(format_table_structure_summary(&xy_sd, "en"), "XY table \u{00b7} 20 rows, 7 data sets (Mean / SD)");
    assert_eq!(format_table_structure_summary(&col_tbl, "en"), "Column table \u{00b7} 20 rows, 7 columns");
    assert_eq!(format_table_structure_summary(&grp_tbl, "en"), "Grouped table \u{00b7} 10 rows, 4 data sets, 2 replicates");
    assert_eq!(format_table_structure_summary(&nested_tbl, "en"), "Nested table \u{00b7} 8 rows, 3 groups, 4 subcolumns");

    // Pseudo locale wraps every localized noun in `⟦…⟧` so pseudo_locale_audit never flags bare ASCII prose.
    let pseudo = format_table_structure_summary(&xy_rep, crate::i18n::PSEUDO_LOCALE);
    assert!(
        pseudo.contains("⟦XY⟧")
            && pseudo.contains("⟦table⟧")
            && pseudo.contains("⟦rows⟧")
            && pseudo.contains("⟦data sets⟧")
            && pseudo.contains("⟦replicates⟧"),
        "pseudo={pseudo}"
    );
    assert!(!pseudo.contains('×'), "must not emit ambiguous × readout: {pseudo}");

    doc.add_data_sheet(xy_rep).unwrap();
    let cand_lbl = format_retarget_candidate_label(&doc, &SheetId::new("xy-rep"), "Dose response", TableKind::Xy, "en");
    assert_eq!(cand_lbl, "Dose response \u{2014} XY table \u{00b7} 20 rows, 7 data sets, 3 replicates");
}

#[test]
fn survival_km_and_cox_expose_status_coding_and_reject_duplicate_codes() {
    use super::super::FrameInspectMeta;
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{SurvivalAnalysisSpec, SurvivalOtherValuePolicy};

    let (doc, mv_id) = make_mv_doc(&["Time", "Status", "Group", "Age"]);
    let h = EguiUnitHarness::new(1024.0, 900.0);

    // 1. Kaplan-Meier exposes event_code, censored_code, treat_other_as, ratio_median_ci
    let mut app_km = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc.clone()));
    let km_spec = AnalysisSpec::new(
        "res-km",
        mv_id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: Default::default(),
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: Some(2),
            event_code: Some(1.0),
            censored_code: Some(1.0), // duplicate code must trigger validation error
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            ratio_median_ci: true,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
        }),
    )
    .unwrap();
    app_km.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-km") };
    app_km.canvas_dialogs.edit_params =
        EditAnalysisParametersState { draft: Some(km_spec), active_tab: String::from("experimental_design"), ..Default::default() };

    let mut state = StatsModalsEguiState::default();
    let mut meta = FrameInspectMeta::default();
    for _ in 0..2 {
        meta = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_km, &mut state, tokens, m, intents);
            })
            .meta;
    }
    for wid in [
        "edit.km.ratio_median_ci",
        "edit.surv.event_code",
        "edit.surv.censored_code",
        "edit.surv.other.exclude",
        "edit.surv.other.censor",
        "edit.surv.other.event",
    ] {
        assert!(meta.find_by_widget_id(wid).is_some(), "KM modal must expose `{wid}`");
    }
    assert!(state.numeric_field_errors.contains_key("edit.surv.code_conflict"), "identical event/censored codes must block OK");

    // 2. Cox PH exposes event_code, censored_code, treat_other_as
    let mut app_cox = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let cox_spec = AnalysisSpec::new(
        "res-cox",
        mv_id,
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![3],
            reference_levels: Vec::new(),
            tie_method: Default::default(),
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: Some(2.0),
            censored_code: Some(0.0),
            treat_other_as: SurvivalOtherValuePolicy::Censor,
        }),
    )
    .unwrap();
    app_cox.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-cox") };
    app_cox.canvas_dialogs.edit_params =
        EditAnalysisParametersState { draft: Some(cox_spec), active_tab: String::from("experimental_design"), ..Default::default() };
    let mut state_cox = StatsModalsEguiState::default();
    let mut meta_cox = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_cox = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_cox, &mut state_cox, tokens, m, intents);
            })
            .meta;
    }
    for wid in ["edit.surv.event_code", "edit.surv.censored_code", "edit.surv.other.exclude", "edit.surv.other.censor", "edit.surv.other.event"] {
        assert!(meta_cox.find_by_widget_id(wid).is_some(), "Cox modal must expose `{wid}`");
    }
    assert!(!state_cox.numeric_field_errors.contains_key("edit.surv.code_conflict"), "distinct event/censored codes must be valid");
}

#[test]
fn pca_clustering_and_factorial_modals_expose_wired_options_and_validation() {
    use super::super::FrameInspectMeta;
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{
        ClusterDirection, FactorialComparisonFamilyMode, GroupedTable, KMeansAlgorithm, MultiplicityMethod, MultivariateSpec, PcaRetentionRule,
        RepeatedMeasuresDesign, SubcolumnMode,
    };

    let (doc_mv, mv_id) = make_mv_doc(&["X1", "X2", "X3", "X4"]);
    let h = EguiUnitHarness::new(1024.0, 900.0);

    // 1. PCA: retention_rule + parallel_analysis_seed
    let mut app_pca = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_mv.clone()));
    let pca_spec = AnalysisSpec::new(
        "res-pca",
        mv_id.clone(),
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: Some(77),
            pcr_outcome_column: None,
            retention_rule: PcaRetentionRule::CumulativeVariancePercent(85.0),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    app_pca.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-pca") };
    app_pca.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(pca_spec), ..Default::default() };
    let mut st_pca = StatsModalsEguiState::default();
    let mut meta_pca = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_pca = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_pca, &mut st_pca, tokens, m, intents);
            })
            .meta;
    }
    for wid in ["edit.pca.parallel_seed", "edit.pca.retention_rule", "edit.pca.retention.cum_var_val"] {
        assert!(meta_pca.find_by_widget_id(wid).is_some(), "PCA modal must expose `{wid}`");
    }

    // 2. Clustering: cluster_direction, cut_height (negative rejected), kmeans_algorithm, consensus_optimal_k
    let mut app_cl = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_mv));
    let cl_spec = AnalysisSpec::new(
        "res-cl",
        mv_id,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(3),
            distance: Default::default(),
            linkage: Default::default(),
            k_sweep_max: Some(6),
            consensus_optimal_k: true,
            kmeans_algorithm: KMeansAlgorithm::HartiganWong,
            cluster_direction: ClusterDirection::Both,
            cut_height: Some(-1.0), // negative cut height must block OK
            emit_anova_tab: false,
        }),
    )
    .unwrap();
    app_cl.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-cl") };
    app_cl.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(cl_spec), ..Default::default() };
    let mut st_cl = StatsModalsEguiState::default();
    let mut meta_cl = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_cl = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_cl, &mut st_cl, tokens, m, intents);
            })
            .meta;
    }
    for wid in [
        "edit.cluster.dir.rows",
        "edit.cluster.dir.cols",
        "edit.cluster.dir.both",
        "edit.cluster.cut_height",
        "edit.cluster.kmeans_alg.lloyd",
        "edit.cluster.kmeans_alg.hartigan_wong",
        "edit.cluster.kmeans_alg.macqueen",
        "edit.cluster.consensus_optimal_k",
    ] {
        assert!(meta_cl.find_by_widget_id(wid).is_some(), "Clustering modal must expose `{wid}`");
    }
    assert!(st_cl.numeric_field_errors.contains_key("edit.cluster.cut_height_neg"), "negative cut_height must populate numeric_field_errors");

    // 3. Factorial ANOVA: fit_reml_on_missing on RM tab + comparison_family_mode & preselected_pairs on Comparisons tab
    let mut doc_grp = ProjectDocument::new("Fac Test").unwrap();
    let grp = DataSheet::new("grp-1", "Two-Way", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap())).unwrap();
    doc_grp.add_data_sheet(grp).unwrap();
    let mut app_fac = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_grp));
    let mut fac = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        fit_reml_on_missing: true,
        comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
        preselected_pairs: vec![(0, 1)],
        ..Default::default()
    };
    fac.multiplicity.method = MultiplicityMethod::Dunnett { control_column: 0 };
    let fac_spec = AnalysisSpec::new("res-fac", "grp-1", AnalysisKind::FactorialAnova(fac)).unwrap();
    app_fac.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-fac") };
    app_fac.canvas_dialogs.edit_params = EditAnalysisParametersState {
        draft: Some(fac_spec),
        paired_or_matched: true,
        active_tab: String::from("repeated_measures"),
        ..Default::default()
    };
    let mut st_fac = StatsModalsEguiState::default();
    let mut meta_rm = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_rm = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_fac, &mut st_fac, tokens, m, intents);
            })
            .meta;
    }
    assert!(meta_rm.find_by_widget_id("edit.fac.fit_reml_on_missing").is_some(), "Factorial RM tab must expose fit_reml_on_missing");

    st_fac.active_tab = String::from("multiple_comparisons");
    let mut meta_mc = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_mc = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_fac, &mut st_fac, tokens, m, intents);
            })
            .meta;
    }
    for wid in [
        "edit.fac.comparison_family_mode",
        "edit.fac.preselected.0.a",
        "edit.fac.preselected.0.b",
        "edit.fac.preselected.0.remove",
        "edit.fac.preselected.add",
    ] {
        assert!(meta_mc.find_by_widget_id(wid).is_some(), "Factorial Comparisons tab must expose `{wid}`");
    }
    assert!(
        st_fac.numeric_field_errors.contains_key("edit.fac.preselected_pairs"),
        "PreselectedPairs + Dunnett conflict must populate numeric_field_errors"
    );
}

#[test]
fn emptied_pca_seed_keeps_parallel_analysis_and_unsupported_family_is_flagged() {
    use super::super::UiIntent;
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{FactorialComparisonFamilyMode, GroupedTable, MultiplicityMethod, MultivariateSpec, PcaRetentionRule, SubcolumnMode};

    let h = EguiUnitHarness::new(1024.0, 900.0);
    let frame = |app: &crate::UiApp, state: &mut StatsModalsEguiState, events: Vec<egui::Event>| {
        let mut raw = h.raw_input();
        raw.events = events;
        let res = h.run_with_input(raw, |ui, tokens, meta, intents| {
            let _ = render_stat_params_modal(ui.ctx(), app, state, tokens, meta, intents);
        });
        (res.meta, res.intents)
    };

    let (doc, mv_id) = make_mv_doc(&["X1", "X2", "X3"]);
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let pca = AnalysisSpec::new(
        "res-pca",
        mv_id,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: Some(42),
            pcr_outcome_column: None,
            retention_rule: PcaRetentionRule::CumulativeVariancePercent(85.0),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-pca") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(pca), ..Default::default() };
    let mut state = StatsModalsEguiState::default();
    let _ = frame(&app, &mut state, Vec::new());
    let (meta, _) = frame(&app, &mut state, Vec::new());
    let pos = meta.find_by_widget_id("edit.pca.parallel_seed").expect("seed field").clipped_rect.right_center() - egui::vec2(4.0, 0.0);
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let _ = frame(&app, &mut state, vec![egui::Event::PointerMoved(pos), button(true)]);
    let _ = frame(&app, &mut state, vec![button(false)]);
    let (_, intents) = frame(&app, &mut state, vec![key(egui::Key::End), key(egui::Key::Backspace), key(egui::Key::Backspace)]);
    assert!(state.numeric_field_errors.contains_key("edit.pca.parallel_seed"), "an empty seed must block OK");
    assert!(intents.is_empty(), "an empty seed must not switch parallel analysis off: {:?}", intents.intents());
    let (_, intents) = frame(&app, &mut state, vec![egui::Event::Text(String::from("9"))]);
    assert!(!state.numeric_field_errors.contains_key("edit.pca.parallel_seed"));
    assert!(matches!(intents.intents(), [UiIntent::SetEditParamsDraft { .. }]), "{:?}", intents.intents());

    let mut doc = ProjectDocument::new("Family").unwrap();
    let grouped = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
    doc.add_data_sheet(DataSheet::new("grp-1", "Two-Way", TableArchetype::Grouped(grouped)).unwrap()).unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let mut fac = FactorialAnovaSpec { comparison_family_mode: FactorialComparisonFamilyMode::CellsDifferingByOneFactor, ..Default::default() };
    for (method, conflict) in [(MultiplicityMethod::Duncan, true), (MultiplicityMethod::Bonferroni, false)] {
        fac.multiplicity.method = method;
        let spec = AnalysisSpec::new("res-fac", "grp-1", AnalysisKind::FactorialAnova(fac.clone())).unwrap();
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-fac") };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec), ..Default::default() };
        let mut state = StatsModalsEguiState::default();
        let _ = frame(&app, &mut state, Vec::new());
        state.active_tab = String::from("multiple_comparisons");
        let _ = frame(&app, &mut state, Vec::new());
        assert_eq!(state.numeric_field_errors.contains_key("edit.fac.comparison_family_mode"), conflict, "{method:?}");
    }
}

#[test]
fn cb_1895_cb_1896_dunnett_lists_mv_group_levels_and_formula_preview_reflects_custom_terms() {
    use super::model_formula::build_live_symbolic_formula;
    use super::stat_params::dunnett_control_options;
    use curvebook_doc::{AncovaSpec, Cell, FormulaTerm, GlmFamily, GlmSpec, ModelFormulaSpec, MultipleVariablesTable, VariableRole};

    let mut doc = ProjectDocument::new("CB-1895-1896").unwrap();
    let mut mv = MultipleVariablesTable::new(3, 6).unwrap();
    mv.variables[0].title = String::from("Score");
    mv.variables[0].role = VariableRole::Continuous;
    mv.variables[1].title = String::from("Group");
    mv.variables[1].role = VariableRole::Categorical;
    mv.variables[2].title = String::from("Age");
    mv.variables[2].role = VariableRole::Continuous;
    for (r, (y, g, x)) in
        [(10.0, "Vehicle", 20.0), (11.0, "Vehicle", 22.0), (15.0, "Low", 25.0), (16.0, "Low", 26.0), (22.0, "High", 30.0), (24.0, "High", 31.0)]
            .into_iter()
            .enumerate()
    {
        mv.variables[0].cells[r] = Cell::number(y);
        mv.variables[1].cells[r] = Cell::text(g);
        mv.variables[2].cells[r] = Cell::number(x);
    }
    doc.add_data_sheet(DataSheet::new("mv-anc", "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    // CB-1895: ANCOVA Dunnett picker lists group levels ("Vehicle", "Low", "High"), NOT table columns ("Score", "Group", "Age").
    let anc_spec = AnalysisSpec::new(
        "res-anc",
        "mv-anc",
        AnalysisKind::Ancova(AncovaSpec { response_column: 0, group_column: 1, covariate_columns: vec![2], ..Default::default() }),
    )
    .unwrap();
    let (title, opts) = dunnett_control_options(&doc, &anc_spec, "en");
    assert!(title.contains("Group"), "expected group title, got {title}");
    assert_eq!(opts, vec![(0, String::from("Vehicle")), (1, String::from("Low")), (2, String::from("High"))]);

    // CB-1896: Live symbolic formula reflects saved ModelFormulaSpec interaction and power terms.
    let glm_spec = AnalysisSpec::new(
        "res-glm",
        "mv-anc",
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1, 2],
            formula: Some(ModelFormulaSpec {
                include_intercept: true,
                terms: vec![FormulaTerm::Main(1), FormulaTerm::Main(2), FormulaTerm::Interaction2(1, 2)],
            }),
            ..Default::default()
        }),
    )
    .unwrap();
    let preview = build_live_symbolic_formula(&glm_spec, &doc).expect("glm preview");
    assert!(preview.contains("Group:Age"), "formula preview must show saved interaction term, got {preview}");
}

#[test]
fn saved_one_way_default_does_not_override_repeated_measures_on_a_grouped_table() {
    use curvebook_doc::{GroupedTable, OneWayAnovaSpec, OneWayMethod, SubcolumnMode};

    let mut doc = ProjectDocument::new("Saved default").unwrap();
    let grouped = GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 4).unwrap();
    doc.add_data_sheet(DataSheet::new("grp-1", "Runs", TableArchetype::Grouped(grouped)).unwrap()).unwrap();
    let anova = |id: &str, method| AnalysisSpec::new(id, "grp-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(method))).unwrap();
    let draft = anova("res-new", OneWayMethod::RepeatedMeasures { geisser_greenhouse: true });

    let welch_default = anova("res-saved", OneWayMethod::WelchAnova);
    assert_eq!(super::apply_saved_default_to_create_spec(&doc, &draft, &welch_default), draft);

    // A saved default the table allows still applies.
    let rm_default = anova("res-saved", OneWayMethod::RepeatedMeasures { geisser_greenhouse: false });
    let applied = super::apply_saved_default_to_create_spec(&doc, &draft, &rm_default);
    assert_eq!(applied.kind, rm_default.kind);
}

/// Click `widget` on `tab` of the parameters dialog for `spec` and return the edited draft with the
/// dialog as it was before the click.
fn click_in_parameters(
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    tab: &str,
    widget: &str,
) -> (Option<AnalysisSpec>, super::super::FrameInspectMeta) {
    use super::super::UiIntent;
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};

    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc.clone()));
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: spec.id.clone() };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec.clone()), ..Default::default() };
    let (h, mut state) = (EguiUnitHarness::new(1024.0, 900.0), StatsModalsEguiState::default());
    let frame = |state: &mut StatsModalsEguiState, events: Vec<egui::Event>| {
        let mut raw = h.raw_input();
        raw.events = events;
        let res = h.run_with_input(raw, |ui, tokens, meta, intents| {
            let _ = render_stat_params_modal(ui.ctx(), &app, state, tokens, meta, intents);
        });
        (res.meta, res.intents)
    };
    let _ = frame(&mut state, Vec::new());
    state.active_tab = tab.to_owned();
    let _ = frame(&mut state, Vec::new());
    let (meta, _) = frame(&mut state, Vec::new());
    let pos = meta.find_by_widget_id(widget).unwrap_or_else(|| panic!("`{widget}` is not shown")).clipped_rect.center();
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let _ = frame(&mut state, vec![egui::Event::PointerMoved(pos), button(true)]);
    let (_, intents) = frame(&mut state, vec![button(false)]);
    let draft = intents.intents().iter().find_map(|intent| match intent {
        UiIntent::SetEditParamsDraft { spec } => Some((**spec).clone()),
        _ => None,
    });
    (draft, meta)
}

#[test]
fn the_grouped_control_picker_names_the_group_that_is_compared() {
    use curvebook_doc::{Cell, GroupedTable, MultiplicityMethod, SubcolumnMode};

    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 3).unwrap();
    grouped.row_titles = vec![String::from("Low"), String::from("Mid"), String::from("High")];
    for (col, data_set) in grouped.data_sets.iter_mut().enumerate() {
        data_set.title = format!("Drug {}", col + 1);
        for row in 0..3 {
            for (sub, cell) in data_set.cells[row].iter_mut().enumerate() {
                *cell = Cell::number((3 * row + 2 * col) as f64 + 0.3 * sub as f64 + 0.1 * (row * col) as f64);
            }
        }
    }
    let sheet = DataSheet::new("grp-1", "Doses", TableArchetype::Grouped(grouped)).unwrap();
    let mut doc = ProjectDocument::new("Control").unwrap();
    doc.add_data_sheet(sheet.clone()).unwrap();
    let mut fac = FactorialAnovaSpec::default();
    fac.multiplicity.method = MultiplicityMethod::Dunnett { control_column: 1 };
    let spec = AnalysisSpec::new("res-fac", "grp-1", AnalysisKind::FactorialAnova(fac)).unwrap();

    let names =
        |spec: &AnalysisSpec| super::stat_params::dunnett_control_options(&doc, spec, "en").1.into_iter().map(|(_, name)| name).collect::<Vec<_>>();
    let compared = |spec: &AnalysisSpec| {
        let AnalysisKind::FactorialAnova(f) = &spec.kind else { panic!("expected a factorial analysis") };
        let MultiplicityMethod::Dunnett { control_column } = f.multiplicity.method else { panic!("expected Dunnett") };
        let shown = super::stat_params::dunnett_control_options(&doc, spec, "en").1.into_iter().find(|(i, _)| *i == control_column).unwrap().1;
        let result = curvebook_stats::run_analysis(&sheet, spec).unwrap();
        assert!(result.pairwise_comparisons.iter().all(|c| c.label_a.ends_with(&shown) || c.label_b.ends_with(&shown)), "{shown}");
        shown
    };
    // A bare number means the row, as in the analysis.
    assert_eq!(names(&spec), ["Low", "Mid", "High"]);
    assert_eq!(compared(&spec), "Mid");

    let tab = "multiple_comparisons";
    let (columns, _) = click_in_parameters(&doc, &spec, tab, "edit.post_hoc.control_factor.1");
    let columns = columns.expect("the column factor can be chosen");
    assert_eq!(names(&columns), ["Drug 1", "Drug 2", "Drug 3", "Drug 4"]);
    let (drug_2, _) = click_in_parameters(&doc, &columns, tab, "edit.post_hoc.control_col.1");
    assert_eq!(compared(&drug_2.expect("a control column can be chosen")), "Drug 2");
}

#[test]
fn three_way_analysis_cannot_be_switched_while_a_control_column_is_chosen() {
    use curvebook_doc::{Cell, FactorialComparisonFamilyMode, GroupedTable, MultiplicityMethod, SubcolumnMode};

    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 3).unwrap();
    for data_set in &mut grouped.data_sets {
        for row in &mut data_set.cells {
            *row = vec![Cell::number(1.0), Cell::number(2.0)];
        }
    }
    let mut doc = ProjectDocument::new("Three-way").unwrap();
    doc.add_data_sheet(DataSheet::new("grp-1", "Doses", TableArchetype::Grouped(grouped)).unwrap()).unwrap();
    let draft = |fac: FactorialAnovaSpec| AnalysisSpec::new("res-fac", "grp-1", AnalysisKind::FactorialAnova(fac)).unwrap();

    let mut control = FactorialAnovaSpec { control_factor: Some(1), ..Default::default() };
    control.multiplicity.method = MultiplicityMethod::Dunnett { control_column: 2 };
    let (edited, meta) = click_in_parameters(&doc, &draft(control), "design", "edit.fac.three_way");
    assert!(edited.is_none(), "{edited:?}");
    let reason = meta.find_by_widget_id("edit.fac.three_way").and_then(|e| e.disabled_reason.clone());
    assert_eq!(reason.as_deref(), Some(crate::i18n::tr("en", "stat_params.fac.reference_blocks_change")));

    // Cells (row 1, column 1) and (row 1, column 2) keep their place.
    let mut cells = FactorialAnovaSpec {
        comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
        preselected_pairs: vec![(0, 1)],
        ..Default::default()
    };
    cells.multiplicity.method = MultiplicityMethod::Bonferroni;
    let (edited, _) = click_in_parameters(&doc, &draft(cells.clone()), "design", "edit.fac.three_way");
    let AnalysisKind::FactorialAnova(three_way) = edited.expect("three-way can be switched on").kind else { panic!("expected a factorial analysis") };
    assert_eq!((three_way.three_way, three_way.preselected_pairs.as_slice()), (true, [(0, 3)].as_slice()));
}

#[test]
fn choosing_another_ancova_group_column_starts_from_its_first_level() {
    use curvebook_doc::{AncovaSpec, MultipleVariablesTable, MultiplicityMethod};

    let mv = MultipleVariablesTable::new(4, 4).unwrap();
    let mut doc = ProjectDocument::new("Groups").unwrap();
    doc.add_data_sheet(DataSheet::new("mv-1", "Trial", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let mut ancova = AncovaSpec { response_column: 0, group_column: 1, covariate_columns: vec![2], ..Default::default() };
    ancova.multiplicity.method = MultiplicityMethod::Dunnett { control_column: 2 };
    let spec = AnalysisSpec::new("res-anc", "mv-1", AnalysisKind::Ancova(ancova)).unwrap();
    let edited = |widget: &str| {
        let AnalysisKind::Ancova(a) = click_in_parameters(&doc, &spec, "design", widget).0.expect("an edited draft").kind else {
            panic!("expected ANCOVA");
        };
        (a.group_column, a.multiplicity.method)
    };
    assert_eq!(edited("edit.ancova.group.3"), (3, MultiplicityMethod::Dunnett { control_column: 0 }));
    // Another response leaves the groups and the control alone.
    assert_eq!(edited("edit.ancova.resp.3"), (1, MultiplicityMethod::Dunnett { control_column: 2 }));
}

#[test]
fn saved_fit_default_keeps_the_new_tables_equation_and_columns() {
    use curvebook_doc::{FitMethod, NonlinearFitSpec};

    let (doc, mv_id) = make_mv_doc(&["V0", "V1", "V2", "V3"]);
    let mut saved_fit = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    (saved_fit.method, saved_fit.mv_x_columns, saved_fit.mv_y_column) = (FitMethod::RobustCauchy, vec![0], Some(1));
    let mut new_fit = NonlinearFitSpec::new("exponential_one_phase_decay");
    (new_fit.mv_x_columns, new_fit.mv_y_column) = (vec![2], Some(3));
    let saved = AnalysisSpec::new("saved-nl", "mv-other", AnalysisKind::NonlinearRegression(Box::new(saved_fit))).unwrap();
    let draft = AnalysisSpec::new("pending-nl", mv_id, AnalysisKind::NonlinearRegression(Box::new(new_fit))).unwrap();

    let applied = super::apply_saved_default_to_create_spec(&doc, &draft, &saved);
    assert_eq!((&applied.id, &applied.source_sheet_id), (&draft.id, &draft.source_sheet_id));
    let AnalysisKind::NonlinearRegression(nl) = &applied.kind else { panic!("expected NonlinearRegression") };
    assert_eq!(nl.method, FitMethod::RobustCauchy, "the saved setting applies");
    assert_eq!(nl.equation_id, "exponential_one_phase_decay");
    assert_eq!((nl.mv_x_columns.as_slice(), nl.mv_y_column), ([2].as_slice(), Some(3)));
}

#[test]
fn saved_dunnett_default_moves_its_control_to_the_first_analyzed_column() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec};

    let mut doc = ProjectDocument::new("ANOVA Default").unwrap();
    let table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 3).unwrap();
    doc.add_data_sheet(DataSheet::new("col-anova", "Cols", TableArchetype::Column(table)).unwrap()).unwrap();
    let saved_multiplicity =
        MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, threshold: 0.01, ..MultiplicitySpec::default() };
    let saved = AnalysisSpec::new(
        "saved-anova",
        "col-other",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity: saved_multiplicity, ..OneWayAnovaSpec::default() }),
    )
    .unwrap();
    let mut draft = AnalysisSpec::new("pending-anova", "col-anova", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    draft.selected_data_sets = vec![1, 2];

    let applied = super::apply_saved_default_to_create_spec(&doc, &draft, &saved);
    assert_eq!(applied.selected_data_sets, vec![1, 2]);
    let AnalysisKind::OneWayAnova(an) = &applied.kind else { panic!("expected OneWayAnova") };
    assert_eq!(an.multiplicity.threshold, 0.01, "the saved setting applies");
    assert_eq!(an.multiplicity.method, MultiplicityMethod::Dunnett { control_column: 1 });
}

#[test]
fn clustering_and_pca_advanced_badge_counts_track_specialist_modifications() {
    use super::super::FrameInspectMeta;
    use super::mv_design::{count_clustering_advanced_modifications, count_pca_advanced_modifications};
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{ClusterDirection, ClusterDistance, ClusterLinkage, KMeansAlgorithm, MultivariateSpec, PcaRetentionRule};

    let default_cl = MultivariateSpec::Clustering {
        k_means_k: None,
        distance: ClusterDistance::Euclidean,
        linkage: ClusterLinkage::Ward,
        k_sweep_max: None,
        consensus_optimal_k: false,
        kmeans_algorithm: KMeansAlgorithm::Lloyd,
        cluster_direction: ClusterDirection::Rows,
        cut_height: None,
        emit_anova_tab: false,
    };
    assert_eq!(count_clustering_advanced_modifications(&default_cl), 0);

    // Non-advanced changes must not bump the Advanced badge count.
    let visible_only_cl = MultivariateSpec::Clustering {
        k_means_k: Some(3),
        distance: ClusterDistance::Manhattan,
        linkage: ClusterLinkage::Complete,
        k_sweep_max: None,
        consensus_optimal_k: false,
        kmeans_algorithm: KMeansAlgorithm::Lloyd,
        cluster_direction: ClusterDirection::Both,
        cut_height: None,
        emit_anova_tab: false,
    };
    assert_eq!(count_clustering_advanced_modifications(&visible_only_cl), 0);

    let modified_cl = MultivariateSpec::Clustering {
        k_means_k: None,
        distance: ClusterDistance::Euclidean,
        linkage: ClusterLinkage::Ward,
        cut_height: Some(2.5),
        k_sweep_max: Some(8),
        kmeans_algorithm: KMeansAlgorithm::HartiganWong,
        consensus_optimal_k: true,
        cluster_direction: ClusterDirection::Rows,
        emit_anova_tab: false,
    };
    assert_eq!(count_clustering_advanced_modifications(&modified_cl), 4);

    let default_pca = MultivariateSpec::Pca {
        standardize: true,
        parallel_analysis_seed: Some(42),
        pcr_outcome_column: None,
        retention_rule: PcaRetentionRule::KaiserOrParallel,
        emit_extra_matrices: false,
    };
    assert_eq!(count_pca_advanced_modifications(&default_pca, None), 0);
    assert_eq!(count_pca_advanced_modifications(&default_pca, Some(0)), 1);
    let supervised_pca = MultivariateSpec::Pca {
        standardize: true,
        parallel_analysis_seed: Some(42),
        pcr_outcome_column: Some(0),
        retention_rule: PcaRetentionRule::KaiserOrParallel,
        emit_extra_matrices: false,
    };
    assert_eq!(count_pca_advanced_modifications(&supervised_pca, None), 1);

    // Render default Clustering & PCA modals and verify collapsed labels and hidden specialist controls.
    let (doc_mv, mv_id) = make_mv_doc(&["X1", "X2", "X3", "X4"]);
    let h = EguiUnitHarness::new(1024.0, 900.0);

    let mut app_cl = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_mv.clone()));
    let cl_spec = AnalysisSpec::new("res-cl-def", mv_id.clone(), AnalysisKind::Multivariate(default_cl)).unwrap();
    app_cl.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-cl-def") };
    app_cl.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(cl_spec), ..Default::default() };
    let mut st_cl = StatsModalsEguiState::default();
    let mut meta_cl = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_cl = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_cl, &mut st_cl, tokens, m, intents);
            })
            .meta;
    }
    assert!(!st_cl.cluster_advanced_open, "Clustering Advanced must start collapsed on defaults");
    assert_eq!(meta_cl.find_by_widget_id("edit.cluster.advanced_toggle").map(|n| n.label.as_str()), Some("Advanced"));
    assert!(meta_cl.find_by_widget_id("edit.cluster.k_means_auto").is_none(), "duplicate k_means_auto checkbox must not render");
    for visible in
        ["edit.cluster.dist.euclidean", "edit.cluster.link.ward", "edit.cluster.dir.rows", "edit.cluster.k_means_k.dec", "edit.cluster.dendrogram"]
    {
        assert!(meta_cl.find_by_widget_id(visible).is_some(), "expected visible Clustering control `{visible}`");
    }
    for hidden in ["edit.cluster.cut_height", "edit.cluster.k_sweep_max.inc", "edit.cluster.kmeans_alg.lloyd", "edit.cluster.consensus_optimal_k"] {
        assert!(meta_cl.find_by_widget_id(hidden).is_none(), "Clustering specialist control `{hidden}` must start hidden");
    }

    // With 2 specialist modifications collapsed, badge reads `(2 modified)`.
    let mod2_cl = MultivariateSpec::Clustering {
        k_means_k: Some(3),
        distance: ClusterDistance::Euclidean,
        linkage: ClusterLinkage::Ward,
        k_sweep_max: Some(8),
        consensus_optimal_k: true,
        kmeans_algorithm: KMeansAlgorithm::Lloyd,
        cluster_direction: ClusterDirection::Rows,
        cut_height: None,
        emit_anova_tab: false,
    };
    app_cl.canvas_dialogs.edit_params.draft = Some(AnalysisSpec::new("res-cl-def", mv_id.clone(), AnalysisKind::Multivariate(mod2_cl)).unwrap());
    st_cl.cluster_advanced_open = false;
    meta_cl = h
        .run(|ui, tokens, m, intents| {
            let _ = render_stat_params_modal(ui.ctx(), &app_cl, &mut st_cl, tokens, m, intents);
        })
        .meta;
    let cl_lbl = meta_cl.find_by_widget_id("edit.cluster.advanced_toggle").expect("cluster advanced toggle").label.clone();
    assert!(cl_lbl.contains("2 modified"), "expected 2 modified badge on collapsed Clustering Advanced, got `{cl_lbl}`");

    // Render default PCA modal and verify collapsed PCR control + modified badge when set.
    let mut app_pca = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_mv));
    let pca_spec = AnalysisSpec::new("res-pca-def", mv_id.clone(), AnalysisKind::Multivariate(default_pca)).unwrap();
    app_pca.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-pca-def") };
    app_pca.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(pca_spec), ..Default::default() };
    let mut st_pca = StatsModalsEguiState::default();
    let mut meta_pca = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_pca = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_pca, &mut st_pca, tokens, m, intents);
            })
            .meta;
    }
    assert!(!st_pca.pca_advanced_open, "PCA Advanced must start collapsed on defaults");
    assert_eq!(meta_pca.find_by_widget_id("edit.pca.advanced_toggle").map(|n| n.label.as_str()), Some("Advanced"));
    assert!(meta_pca.find_by_widget_id("edit.pcr.outcome.0").is_none(), "PCR outcome selector must start hidden under Advanced");
    for visible in ["edit.pca.corr", "edit.pca.cov", "edit.pca.parallel", "edit.pca.parallel_seed", "edit.pca.biplot", "edit.pca.retention_rule"] {
        assert!(meta_pca.find_by_widget_id(visible).is_some(), "expected visible PCA control `{visible}`");
    }

    app_pca.canvas_dialogs.edit_params.draft = Some(AnalysisSpec::new("res-pca-def", mv_id, AnalysisKind::Multivariate(supervised_pca)).unwrap());
    st_pca.pca_advanced_open = false;
    meta_pca = h
        .run(|ui, tokens, m, intents| {
            let _ = render_stat_params_modal(ui.ctx(), &app_pca, &mut st_pca, tokens, m, intents);
        })
        .meta;
    let pca_lbl = meta_pca.find_by_widget_id("edit.pca.advanced_toggle").expect("pca advanced toggle").label.clone();
    assert!(pca_lbl.contains("1 modified"), "expected 1 modified badge on collapsed PCA Advanced, got `{pca_lbl}`");
}

#[test]
fn clustering_invalid_cut_height_forces_advanced_open_and_prevents_collapse() {
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::MultivariateSpec;

    let (doc_mv, mv_id) = make_mv_doc(&["X1", "X2", "X3"]);
    let h = EguiUnitHarness::new(1024.0, 900.0);
    let run_frame = |app: &crate::UiApp, state: &mut StatsModalsEguiState, events: Vec<egui::Event>| {
        let mut raw = h.raw_input();
        raw.events = events;
        let res = h.run_with_input(raw, |ui, tokens, meta, intents| {
            let _ = render_stat_params_modal(ui.ctx(), app, state, tokens, meta, intents);
        });
        (res.meta, res.intents)
    };

    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_mv));
    let cl_spec = AnalysisSpec::new(
        "res-cl-err",
        mv_id.clone(),
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(3),
            distance: Default::default(),
            linkage: Default::default(),
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )
    .unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-cl-err") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(cl_spec), ..Default::default() };
    let mut state = StatsModalsEguiState::default();
    let _ = run_frame(&app, &mut state, Vec::new());
    assert!(!state.cluster_advanced_open);

    // 1. Parse error in `edit.cluster.cut_height` forces Advanced open even if collapsed.
    state.numeric_field_errors.insert(String::from("edit.cluster.cut_height"), String::from("Invalid number"));
    let (meta, _) = run_frame(&app, &mut state, Vec::new());
    assert!(state.cluster_advanced_open, "cut_height parse error must force Clustering Advanced open");
    assert!(meta.find_by_widget_id("edit.cluster.cut_height").is_some(), "cut_height input must be visible while errored");

    // Clicking the disclosure toggle while errored must keep Advanced open.
    let toggle_pos = meta.find_by_widget_id("edit.cluster.advanced_toggle").expect("toggle").clipped_rect.center();
    let click =
        |pressed| egui::Event::PointerButton { pos: toggle_pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let _ = run_frame(&app, &mut state, vec![egui::Event::PointerMoved(toggle_pos), click(true)]);
    let (_, intents) = run_frame(&app, &mut state, vec![click(false)]);
    assert!(state.cluster_advanced_open, "clicking Advanced while cut_height is invalid must keep it open");
    assert!(intents.is_empty(), "clicking Advanced toggle must emit zero draft mutations");

    // 2. Negative cut_height also forces Advanced open and keeps it open until fixed.
    state.numeric_field_errors.clear();
    state.cluster_advanced_open = false;
    app.canvas_dialogs.edit_params.draft = Some(
        AnalysisSpec::new(
            "res-cl-err",
            mv_id.clone(),
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: Some(3),
                distance: Default::default(),
                linkage: Default::default(),
                k_sweep_max: None,
                consensus_optimal_k: false,
                kmeans_algorithm: Default::default(),
                cluster_direction: Default::default(),
                cut_height: Some(-0.5),
                emit_anova_tab: false,
            }),
        )
        .unwrap(),
    );
    let (meta_neg, _) = run_frame(&app, &mut state, Vec::new());
    assert!(state.cluster_advanced_open, "negative cut_height must force Clustering Advanced open");
    assert!(state.numeric_field_errors.contains_key("edit.cluster.cut_height_neg"));
    assert!(meta_neg.find_by_widget_id("edit.cluster.cut_height").is_some());

    // 3. Once cut_height is fixed, clicking Advanced collapses it cleanly.
    app.canvas_dialogs.edit_params.draft = Some(
        AnalysisSpec::new(
            "res-cl-err",
            mv_id,
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: Some(3),
                distance: Default::default(),
                linkage: Default::default(),
                k_sweep_max: None,
                consensus_optimal_k: false,
                kmeans_algorithm: Default::default(),
                cluster_direction: Default::default(),
                cut_height: Some(2.0),
                emit_anova_tab: false,
            }),
        )
        .unwrap(),
    );
    let (meta_ok, _) = run_frame(&app, &mut state, Vec::new());
    assert!(!state.numeric_field_errors.contains_key("edit.cluster.cut_height_neg"));
    let ok_toggle_pos = meta_ok.find_by_widget_id("edit.cluster.advanced_toggle").expect("toggle").clipped_rect.center();
    let click_ok =
        |pressed| egui::Event::PointerButton { pos: ok_toggle_pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let _ = run_frame(&app, &mut state, vec![egui::Event::PointerMoved(ok_toggle_pos), click_ok(true)]);
    let (_, collapse_intents) = run_frame(&app, &mut state, vec![click_ok(false)]);
    assert!(!state.cluster_advanced_open, "once cut_height error is fixed, clicking Advanced must collapse it");
    assert!(collapse_intents.is_empty(), "collapsing Advanced must emit zero draft mutations");
}

#[test]
fn clustering_and_pca_disclosure_toggles_emit_zero_draft_edits() {
    use super::super::FrameInspectMeta;
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::MultivariateSpec;

    let (doc_mv, mv_id) = make_mv_doc(&["X1", "X2", "X3"]);
    let h = EguiUnitHarness::new(1024.0, 900.0);
    h.ctx.enable_accesskit();
    let run_frame = |app: &crate::UiApp, state: &mut StatsModalsEguiState, events: Vec<egui::Event>| {
        let mut raw = h.raw_input();
        raw.events = events;
        let res = h.run_with_input(raw, |ui, tokens, meta, intents| {
            let _ = render_stat_params_modal(ui.ctx(), app, state, tokens, meta, intents);
        });
        (res.meta, res.intents, res.accesskit_update)
    };
    let assert_a11y_expanded = |meta: &FrameInspectMeta, ak: Option<egui::accesskit::TreeUpdate>, wid: &str, expected: bool| {
        let id = meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing `{wid}`")).accesskit_id;
        let update = ak.expect("AccessKit update");
        let (_, node) = update.nodes.iter().find(|(nid, _)| *nid == id).unwrap_or_else(|| panic!("missing AccessKit node for `{wid}`"));
        assert_eq!(node.role(), egui::accesskit::Role::DisclosureTriangle, "`{wid}` must expose DisclosureTriangle role");
        assert_eq!(node.is_expanded(), Some(expected), "`{wid}` AccessKit expanded state mismatch");
    };
    let click_widget = |app: &crate::UiApp, state: &mut StatsModalsEguiState, wid: &str| {
        let (meta, _, _) = run_frame(app, state, Vec::new());
        let pos = meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing `{wid}`")).clipped_rect.center();
        let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let (_, i_down, _) = run_frame(app, state, vec![egui::Event::PointerMoved(pos), btn(true)]);
        let (_, i_up, _) = run_frame(app, state, vec![btn(false)]);
        assert!(i_down.is_empty() && i_up.is_empty(), "toggling `{wid}` must emit zero draft mutations: down={i_down:?} up={i_up:?}");
    };

    // 1. Clustering Advanced disclosure open -> close emits zero intents and updates AccessKit state.
    let mut app_cl = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_mv.clone()));
    let cl_spec = AnalysisSpec::new(
        "res-cl-tog",
        mv_id.clone(),
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(3),
            distance: Default::default(),
            linkage: Default::default(),
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )
    .unwrap();
    app_cl.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-cl-tog") };
    app_cl.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(cl_spec), ..Default::default() };
    let mut st_cl = StatsModalsEguiState::default();
    let _ = run_frame(&app_cl, &mut st_cl, Vec::new());
    let (meta_cl_closed, _, ak_cl_closed) = run_frame(&app_cl, &mut st_cl, Vec::new());
    assert_a11y_expanded(&meta_cl_closed, ak_cl_closed, "edit.cluster.advanced_toggle", false);
    click_widget(&app_cl, &mut st_cl, "edit.cluster.advanced_toggle");
    assert!(st_cl.cluster_advanced_open);
    let (meta_open, _, ak_cl_open) = run_frame(&app_cl, &mut st_cl, Vec::new());
    assert_a11y_expanded(&meta_open, ak_cl_open, "edit.cluster.advanced_toggle", true);
    assert!(meta_open.find_by_widget_id("edit.cluster.cut_height").is_some());
    click_widget(&app_cl, &mut st_cl, "edit.cluster.advanced_toggle");
    assert!(!st_cl.cluster_advanced_open);

    // 2. PCA Advanced disclosure open -> close emits zero intents and updates AccessKit state.
    let mut app_pca = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_mv));
    let pca_spec = AnalysisSpec::new(
        "res-pca-tog",
        mv_id,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: Some(42),
            pcr_outcome_column: None,
            retention_rule: Default::default(),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    app_pca.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-pca-tog") };
    app_pca.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(pca_spec), ..Default::default() };
    let mut st_pca = StatsModalsEguiState::default();
    let _ = run_frame(&app_pca, &mut st_pca, Vec::new());
    let (meta_pca_closed, _, ak_pca_closed) = run_frame(&app_pca, &mut st_pca, Vec::new());
    assert_a11y_expanded(&meta_pca_closed, ak_pca_closed, "edit.pca.advanced_toggle", false);
    click_widget(&app_pca, &mut st_pca, "edit.pca.advanced_toggle");
    assert!(st_pca.pca_advanced_open);
    let (meta_pca_open, _, ak_pca_open) = run_frame(&app_pca, &mut st_pca, Vec::new());
    assert_a11y_expanded(&meta_pca_open, ak_pca_open, "edit.pca.advanced_toggle", true);
    assert!(meta_pca_open.find_by_widget_id("edit.pcr.outcome.0").is_some());
    click_widget(&app_pca, &mut st_pca, "edit.pca.advanced_toggle");
    assert!(!st_pca.pca_advanced_open);
}

#[test]
fn simulate_distributions_seed_input_and_no_monte_carlo_copy() {
    use super::StatsModalsEguiState;
    use crate::dialogs_canvas::ActiveDialog;
    let mut app_sd = crate::UiApp::from_session(curvebook_engine::Session::new());
    app_sd.canvas_dialogs.active_dialog = ActiveDialog::SimulateDistributions;
    let mut st = StatsModalsEguiState::default();
    let h = EguiUnitHarness::new(720.0, 560.0);
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&h.ctx);
    let out = h.run(|ui, tokens, meta, intents| {
        let _ = super::data_generation::render_dialogs_r9_modal(ui.ctx(), &app_sd, &mut st, tokens, meta, intents);
    });
    let seed = out.meta.find_by_widget_id("sim_dist.seed").expect("sim_dist.seed");
    assert!(seed.enabled);
    assert!(out.texts().iter().all(|t| !t.to_ascii_lowercase().contains("monte carlo")), "desktop setup must not mention Monte Carlo");
    st.numeric_field_errors.insert(String::from("sim_dist.seed"), String::from("bad seed"));
    let out_err = h.run(|ui, tokens, meta, intents| {
        let _ = super::data_generation::render_dialogs_r9_modal(ui.ctx(), &app_sd, &mut st, tokens, meta, intents);
    });
    let ok = out_err.meta.find_by_widget_id("modal.ok").expect("modal.ok");
    assert!(!ok.enabled, "invalid seed must disable OK");
}

#[test]
fn contingency_binomial_null_and_gof_expected_dual_locale_accesskit() {
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{Cell, ContingencyMethod, ContingencySpec, ExpectedInputMode, PartsOfWholeTable, ResultSheet, TableArchetype};

    for (preset, dec_text) in [(crate::i18n::LocalePreset::period_comma("en"), "0.25"), (crate::i18n::LocalePreset::comma_semicolon("de"), "0,25")] {
        let mut doc = ProjectDocument::new("cat-hyp").unwrap();
        let mut pow_tbl = PartsOfWholeTable::new(1, 2).unwrap();
        pow_tbl.slice_labels = vec![String::from("Yes"), String::from("No")];
        pow_tbl.data_sets[0].title = String::from("Count");
        pow_tbl.data_sets[0].cells[0][0] = Cell::number(7.0);
        pow_tbl.data_sets[0].cells[1][0] = Cell::number(3.0);
        doc.add_data_sheet(DataSheet::new("pow-1", "Categories", TableArchetype::PartsOfWhole(pow_tbl)).unwrap()).unwrap();
        let bin_spec = AnalysisSpec::new(
            "res-bin",
            "pow-1",
            AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::ExactBinomial, null_proportion: Some(0.5), ..Default::default() }),
        )
        .unwrap();
        doc.add_result_sheet(ResultSheet::new(bin_spec.clone()).unwrap()).unwrap();
        let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
        app.locale_preset = preset.clone();
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-bin") };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(bin_spec), ..Default::default() };
        let h = EguiUnitHarness::new(1024.0, 900.0);
        h.ctx.enable_accesskit();
        let mut state = StatsModalsEguiState::default();
        let frame = |a: &crate::UiApp, st: &mut StatsModalsEguiState, evs: Vec<egui::Event>| {
            let mut raw = h.raw_input();
            raw.events = evs;
            let res = h.run_with_input(raw, |ui, tokens, meta, intents| {
                let _ = render_stat_params_modal(ui.ctx(), a, st, tokens, meta, intents);
            });
            (res.meta, res.intents, res.accesskit_update)
        };
        let _ = frame(&app, &mut state, Vec::new());
        let (meta, _, ak) = frame(&app, &mut state, Vec::new());
        let entry = meta.find_by_widget_id("edit.cont.null_p0.input").expect("null p0 input");
        let pos = entry.clipped_rect.center();
        assert!(meta.find_by_widget_id("edit.cont.null_p0.unit.prop").is_some() && meta.find_by_widget_id("edit.cont.null_p0.unit.pct").is_some());
        let ak_node = ak.as_ref().and_then(|u| u.nodes.iter().find(|(nid, _)| *nid == entry.accesskit_id).map(|(_, n)| n));
        assert!(
            ak_node.is_some_and(|n| n.role() == egui::accesskit::Role::TextInput && (!n.labelled_by().is_empty() || n.label().is_some())),
            "null p0 AccessKit node must be a labelled TextInput: {ak_node:?}"
        );
        let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let _ = frame(&app, &mut state, vec![egui::Event::PointerMoved(pos), btn(true), btn(false)]);
        let sel_all = vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: Some(egui::Key::A),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: Some(egui::Key::A),
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
        ];
        let (_, intents_ok, _) = frame(&app, &mut state, [sel_all.clone(), vec![egui::Event::Text(dec_text.to_owned())]].concat());
        assert!(!state.numeric_field_errors.contains_key("edit.cont.null_p0.input"), "valid {dec_text} in {}", preset.locale);
        assert!(!intents_ok.is_empty());
        let (meta_bad, _, _) = frame(&app, &mut state, [sel_all, vec![egui::Event::Text(String::from("1"))]].concat());
        assert!(
            state.numeric_field_errors.contains_key("edit.cont.null_p0.input")
                && meta_bad.find_by_widget_id("edit.cont.null_p0.input.error").is_some()
        );

        let gof_spec = AnalysisSpec::new(
            "res-gof",
            "pow-1",
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
                expected_input_mode: Some(ExpectedInputMode::Counts),
                expected_proportions: Some(vec![6.0, 4.0]),
                ..Default::default()
            }),
        )
        .unwrap();
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-gof") };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(gof_spec), ..Default::default() };
        let (meta_gof, _, _) = frame(&app, &mut StatsModalsEguiState::default(), Vec::new());
        for wid in [
            "edit.cont.gof.mode.equal",
            "edit.cont.gof.mode.proportions",
            "edit.cont.gof.mode.counts",
            "edit.cont.gof.expected.0",
            "edit.cont.gof.expected.1",
            "edit.cont.gof.sum",
        ] {
            assert!(meta_gof.find_by_widget_id(wid).is_some(), "missing {wid}");
        }
    }
}
