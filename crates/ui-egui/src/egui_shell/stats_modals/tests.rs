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
    use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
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

    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = StatsModalsEguiState::default();
    let raw = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 900.0))), ..Default::default() };
    let mut meta0 = FrameInspectMeta::default();
    let mut out0 = ctx.run_ui(raw(), |ui| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta0, &mut PendingUiIntents::default());
    });
    out0.textures_delta.clear();

    let field_entry = meta0
        .entries
        .iter()
        .find(|e| e.widget_id == "edit.auc.baseline.value")
        .expect("edit.auc.baseline.value must render on Fixed baseline")
        .clone();
    ctx.memory_mut(|m| m.request_focus(field_entry.egui_id));
    ctx.data_mut(|d| d.insert_temp(field_entry.egui_id, String::from("abc")));
    let mut out_err = ctx.run_ui(raw(), |ui| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
    });
    out_err.textures_delta.clear();

    let err_msg =
        state.numeric_field_errors.get("edit.auc.baseline.value").expect("invalid baseline text must populate numeric_field_errors").clone();

    // Render one settled frame and confirm the error text appears once, not twice.
    let mut out = ctx.run_ui(raw(), |ui| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
    });
    out.textures_delta.clear();

    fn count_text(shapes: &[egui::Shape], needle: &str) -> usize {
        shapes
            .iter()
            .map(|s| match s {
                egui::Shape::Text(t) => usize::from(t.galley.text().contains(needle)),
                egui::Shape::Vec(v) => count_text(v, needle),
                _ => 0,
            })
            .sum()
    }
    let shape_list: Vec<egui::Shape> = out.shapes.into_iter().map(|cs| cs.shape).collect();
    let err_count = count_text(&shape_list, &err_msg);
    assert_eq!(err_count, 1, "AUC fixed baseline error must render once, got {err_count} (err={err_msg:?})");
}

#[test]
fn randomize_groups_high_weights_with_permuted_block_never_panics_or_collapses() {
    use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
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

    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = StatsModalsEguiState::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::default();
    for step in 1..=2 {
        meta = FrameInspectMeta::default();
        let raw = egui::RawInput {
            time: Some(step as f64),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
    }

    // Click Permuted block radio to initialize block_sizes from w_sum = 100.
    let block_rect = meta.entries.iter().find(|e| e.widget_id == "rand_groups.sch.block").expect("block radio").clipped_rect;
    let pos = block_rect.center();
    let click_raw = |down: bool, t: f64| egui::RawInput {
        time: Some(t),
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
        events: vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: down, modifiers: egui::Modifiers::NONE },
        ],
        ..Default::default()
    };
    let mut intents = PendingUiIntents::default();
    let mut out_down = ctx.run_ui(click_raw(true, 3.0), |ui| {
        let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut intents);
    });
    out_down.textures_delta.clear();
    let mut out_up = ctx.run_ui(click_raw(false, 3.1), |ui| {
        let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut intents);
    });
    out_up.textures_delta.clear();
    let updated = intents
        .intents()
        .iter()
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
        meta2 = FrameInspectMeta::default();
        let raw = egui::RawInput {
            time: Some(step as f64),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
            ..Default::default()
        };
        let mut out2 = ctx.run_ui(raw, |ui| {
            let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta2, &mut PendingUiIntents::default());
        });
        out2.textures_delta.clear();
    }
    let plus_pos = meta2.entries.iter().find(|e| e.widget_id == "rand_groups.block.inc").expect("block inc").clipped_rect.center();
    let mut step_intents = PendingUiIntents::default();
    for (idx, down) in [true, false].into_iter().enumerate() {
        let r = egui::RawInput {
            time: Some(6.0 + (idx as f64) * 0.1),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
            events: vec![
                egui::Event::PointerMoved(plus_pos),
                egui::Event::PointerButton { pos: plus_pos, button: egui::PointerButton::Primary, pressed: down, modifiers: egui::Modifiers::NONE },
            ],
            ..Default::default()
        };
        let mut out_step = ctx.run_ui(r, |ui| {
            let _ = render_dialogs_r9_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut step_intents);
        });
        out_step.textures_delta.clear();
    }
    if let Some(UiIntent::UpdateRandomizeGroupsState(stepped)) =
        step_intents.intents().iter().rfind(|i| matches!(i, UiIntent::UpdateRandomizeGroupsState(_)))
    {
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
    use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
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

    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = StatsModalsEguiState::default();
    let raw = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 900.0))), ..Default::default() };
    let mut out0 = ctx.run_ui(raw(), |ui| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
    });
    out0.textures_delta.clear();

    state.numeric_field_errors.insert(String::from("edit.roc.prespecified_cutpoint"), String::from("Enter a finite cutpoint"));
    let mut meta = FrameInspectMeta::default();
    let mut out1 = ctx.run_ui(raw(), |ui| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut PendingUiIntents::default());
    });
    out1.textures_delta.clear();
    let painted_error = out1.shapes.iter().any(|cs| match &cs.shape {
        egui::epaint::Shape::Text(t) => t.galley.text().contains("Enter a finite cutpoint"),
        _ => false,
    });
    assert!(painted_error, "ROC prespecified cutpoint error text must render when numeric_field_errors is populated");
}

#[test]
fn linear_regression_drafts_format_with_comma_decimal_locale() {
    use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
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

    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = StatsModalsEguiState::default();
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 900.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        let _ = render_stat_params_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
    });
    out.textures_delta.clear();

    assert_eq!(state.lin_x_min_draft, "0,5");
    assert_eq!(state.lin_x_max_draft, "12,25");
    assert_eq!(state.lin_plot_min_draft, "-1,5");
    assert_eq!(state.lin_plot_max_draft, "15,75");
}
