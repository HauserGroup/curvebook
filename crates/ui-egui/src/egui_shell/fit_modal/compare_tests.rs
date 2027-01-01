use curvebook_doc::{ModelComparisonMethod, ModelComparisonSpec, NonlinearFitSpec};

use super::default_alt_equation_id;
use crate::egui_shell::fit_modal::helpers::compute_fit_alerts;

#[test]
fn cb_616_straight_line_aicc_does_not_default_to_self_comparison() {
    let mut nl = NonlinearFitSpec::new("straight_line");
    let alt = default_alt_equation_id(&nl, ModelComparisonMethod::Aicc, "straight_line");
    assert_ne!(alt, "straight_line", "default_alt_equation_id must not self-compare straight_line");

    nl.comparison = Some(ModelComparisonSpec::Aicc { alternative_equation_id: String::from("straight_line") });
    nl.comparison_method = Some(ModelComparisonMethod::Aicc);
    let state = crate::egui_shell::fit_modal::FitModalEguiState::default();
    let preset = crate::i18n::LocalePreset::for_locale("en");
    let (_alerts, blocking) = compute_fit_alerts(&nl, &[], &state, &preset);
    assert!(blocking.is_some(), "self-comparison must produce a blocking alert");
}

#[test]
fn compare_tab_exposes_parameter_invariance_and_theoretical_value_controls() {
    use super::{FitCompareTabCtx, render_fit_compare_tab};
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ModelComparisonQuestion, SheetId};

    let mut nl = NonlinearFitSpec::new("michaelis_menten");
    nl.comparison = Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: String::from("straight_line") });
    nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
    nl.comparison_question = Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: vec![String::from("Vmax")] });
    let spec = AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("xy-1"), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    let params = vec![String::from("Vmax"), String::from("Km")];
    let preset = crate::i18n::LocalePreset::for_locale("en");
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = crate::egui_shell::fit_modal::FitModalEguiState::default();
    let raw = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };

    let mut meta_inv = FrameInspectMeta::default();
    let mut out1 = ctx.run_ui(raw(), |ui| {
        render_fit_compare_tab(
            ui,
            &FitCompareTabCtx { doc: None, spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
            &mut state,
            &tokens,
            &mut meta_inv,
            &mut PendingUiIntents::default(),
        );
    });
    out1.textures_delta.clear();
    assert!(meta_inv.find_by_widget_id("fit.cmp.shared.Vmax").is_some(), "must render shared-parameter checkbox for Vmax");
    assert!(meta_inv.find_by_widget_id("fit.cmp.shared.Km").is_some(), "must render shared-parameter checkbox for Km");

    nl.comparison_question = Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("Km"), theoretical_value: 2.5 });
    let mut meta_theo = FrameInspectMeta::default();
    let mut out2 = ctx.run_ui(raw(), |ui| {
        render_fit_compare_tab(
            ui,
            &FitCompareTabCtx { doc: None, spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
            &mut state,
            &tokens,
            &mut meta_theo,
            &mut PendingUiIntents::default(),
        );
    });
    out2.textures_delta.clear();
    assert!(meta_theo.find_by_widget_id("fit.cmp.theo.param.Km").is_some(), "must render theoretical parameter radio");
    assert!(meta_theo.find_by_widget_id("fit.cmp.theo.value").is_some(), "must render theoretical value textbox");

    // Invalid or cleared theoretical value must produce a blocking alert in compute_fit_alerts.
    state.open_session_sheet_id = Some(String::from("res-fit"));
    state.compare_theoretical_draft = String::from("abc");
    let (_alerts_bad, blocking_bad) = compute_fit_alerts(&nl, &params, &state, &preset);
    assert!(blocking_bad.is_some(), "non-numeric compare_theoretical_draft must block OK/Apply");
    state.compare_theoretical_draft.clear();
    let (_alerts_empty, blocking_empty) = compute_fit_alerts(&nl, &params, &state, &preset);
    assert!(blocking_empty.is_some(), "blank compare_theoretical_draft during active session must block OK/Apply");
    state.compare_theoretical_draft = String::from("2.5");
    let (_alerts_ok, blocking_ok) = compute_fit_alerts(&nl, &params, &state, &preset);
    assert!(blocking_ok.is_none(), "valid compare_theoretical_draft must clear blocking alert");
}

#[test]
fn cb_1515_contrast_control_picker_uses_source_column_indices_for_subset() {
    use super::{FitCompareTabCtx, fit_dataset_entries_for_contrasts, render_fit_compare_tab, resolve_contrast_control_column};
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CurveContrastFamily, CurveParameterContrastSpec, DataSheet, ProjectDocument, SheetId, SubcolumnMode,
        TableArchetype, XyTable,
    };

    let mut doc = ProjectDocument::new("Subset Contrasts").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 4, 3).unwrap();
    xy.data_sets[0].title = String::from("Excluded0");
    xy.data_sets[1].title = String::from("Ctrl1");
    xy.data_sets[2].title = String::from("Drug2");
    xy.data_sets[3].title = String::from("Drug3");
    doc.data_sheets.push(DataSheet::new("xy-1", "Assay", TableArchetype::Xy(xy)).unwrap());

    let mut nl = NonlinearFitSpec::new("michaelis_menten");
    nl.parameter_contrasts = Some(CurveParameterContrastSpec { family: CurveContrastFamily::AllPairs, ..CurveParameterContrastSpec::default() });
    let mut spec = AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("xy-1"), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    spec.selected_data_sets = vec![1, 2, 3];

    let entries = fit_dataset_entries_for_contrasts(Some(&doc), &spec, &nl);
    assert_eq!(entries, vec![(1, String::from("Ctrl1")), (2, String::from("Drug2")), (3, String::from("Drug3"))]);
    assert_eq!(resolve_contrast_control_column(CurveContrastFamily::AllPairs, &entries), 1);
    assert_eq!(resolve_contrast_control_column(CurveContrastFamily::VsControl { control_dataset_index: 0 }, &entries), 1);
    assert_eq!(resolve_contrast_control_column(CurveContrastFamily::VsControl { control_dataset_index: 2 }, &entries), 2);

    // Verify the rendered control combobox reports source column index 2 and label "Drug2".
    nl.parameter_contrasts = Some(CurveParameterContrastSpec {
        family: CurveContrastFamily::VsControl { control_dataset_index: 2 },
        ..CurveParameterContrastSpec::default()
    });
    spec.kind = AnalysisKind::NonlinearRegression(Box::new(nl.clone()));
    let params = vec![String::from("Vmax"), String::from("Km")];
    let preset = crate::i18n::LocalePreset::for_locale("en");
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = crate::egui_shell::fit_modal::FitModalEguiState::default();
    let raw = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::default();
    let mut out = ctx.run_ui(raw(), |ui| {
        render_fit_compare_tab(
            ui,
            &FitCompareTabCtx { doc: Some(&doc), spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
            &mut state,
            &tokens,
            &mut meta,
            &mut intents,
        );
    });
    out.textures_delta.clear();
    let combo = meta.find_by_widget_id("fit.cmp.contrast.control_dataset").expect("control combobox");
    assert_eq!(combo.label, "Drug2");
    assert_eq!(combo.value, Some(serde_json::json!(2)));

    // Switching from AllPairs to VsControl must default to column 1 (first selected column), not 0.
    nl.parameter_contrasts = Some(CurveParameterContrastSpec { family: CurveContrastFamily::AllPairs, ..CurveParameterContrastSpec::default() });
    spec.kind = AnalysisKind::NonlinearRegression(Box::new(nl.clone()));
    let mut meta_all = FrameInspectMeta::default();
    let mut out2 = ctx.run_ui(raw(), |ui| {
        render_fit_compare_tab(
            ui,
            &FitCompareTabCtx { doc: Some(&doc), spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
            &mut state,
            &tokens,
            &mut meta_all,
            &mut PendingUiIntents::default(),
        );
    });
    out2.textures_delta.clear();
    let vs_btn = meta_all.find_by_widget_id("fit.cmp.contrast.family.vs_control").expect("vs_control segment");
    let click_pos = vs_btn.clipped_rect.center();
    let mut click_intents = PendingUiIntents::default();
    for pressed in [true, false] {
        let mut raw_click = raw();
        raw_click.events.push(egui::Event::PointerMoved(click_pos));
        raw_click.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out_c = ctx.run_ui(raw_click, |ui| {
            render_fit_compare_tab(
                ui,
                &FitCompareTabCtx { doc: Some(&doc), spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
                &mut state,
                &tokens,
                &mut FrameInspectMeta::default(),
                &mut click_intents,
            );
        });
        out_c.textures_delta.clear();
    }
    let updated_family = click_intents.intents().iter().find_map(|intent| match intent {
        UiIntent::SetEditParamsDraft { spec } => match &spec.kind {
            AnalysisKind::NonlinearRegression(fit) => fit.parameter_contrasts.as_ref().map(|c| c.family),
            _ => None,
        },
        _ => None,
    });
    assert_eq!(updated_family, Some(CurveContrastFamily::VsControl { control_dataset_index: 1 }));
}

#[test]
fn contrast_ratio_direction_selector_updates_draft_and_stays_silent_when_untouched() {
    use super::{FitCompareTabCtx, render_fit_compare_tab};
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CurveParameterContrastSpec, DataSheet, PotencyRatioDirection, ProjectDocument, SheetId, SubcolumnMode,
        TableArchetype, XyTable,
    };

    let mut doc = ProjectDocument::new("RatioDir").unwrap();
    let xy = XyTable::new(SubcolumnMode::Single, 2, 4).unwrap();
    doc.data_sheets.push(DataSheet::new("xy-1", "Assay", TableArchetype::Xy(xy)).unwrap());

    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.parameter_contrasts = Some(CurveParameterContrastSpec {
        potency_ratio_direction: PotencyRatioDirection::RelativePotencyAOverB,
        include_parallelism_test: false,
        ..CurveParameterContrastSpec::default()
    });
    let spec = AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("xy-1"), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    let params = vec![String::from("Bottom"), String::from("Top"), String::from("LogEC50"), String::from("HillSlope")];
    let preset = crate::i18n::LocalePreset::for_locale("en");
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = crate::egui_shell::fit_modal::FitModalEguiState::default();
    let raw = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 900.0))), ..Default::default() };

    let mut meta = FrameInspectMeta::default();
    let mut untouched_intents = PendingUiIntents::default();
    let mut out = ctx.run_ui(raw(), |ui| {
        render_fit_compare_tab(
            ui,
            &FitCompareTabCtx { doc: Some(&doc), spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
            &mut state,
            &tokens,
            &mut meta,
            &mut untouched_intents,
        );
    });
    out.textures_delta.clear();
    assert!(untouched_intents.intents().is_empty(), "untouched compare tab must emit zero draft intents");
    let rp_btn = meta.find_by_widget_id("fit.cmp.contrast.ratio_dir.relative_potency").expect("relative potency segment");
    let fc_btn = meta.find_by_widget_id("fit.cmp.contrast.ratio_dir.fold_change").expect("fold-change segment");
    assert_eq!(rp_btn.value, Some(serde_json::json!(true)));
    assert_eq!(fc_btn.value, Some(serde_json::json!(false)));

    let click_pos = fc_btn.clipped_rect.center();
    let mut click_intents = PendingUiIntents::default();
    for pressed in [true, false] {
        let mut raw_click = raw();
        raw_click.events.push(egui::Event::PointerMoved(click_pos));
        raw_click.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out_c = ctx.run_ui(raw_click, |ui| {
            render_fit_compare_tab(
                ui,
                &FitCompareTabCtx { doc: Some(&doc), spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
                &mut state,
                &tokens,
                &mut FrameInspectMeta::default(),
                &mut click_intents,
            );
        });
        out_c.textures_delta.clear();
    }
    let updated_pc = click_intents.intents().iter().find_map(|intent| match intent {
        UiIntent::SetEditParamsDraft { spec } => match &spec.kind {
            AnalysisKind::NonlinearRegression(fit) => fit.parameter_contrasts.clone(),
            _ => None,
        },
        _ => None,
    });
    let updated_pc = updated_pc.expect("clicking fold-change segment must emit updated parameter_contrasts");
    assert_eq!(updated_pc.potency_ratio_direction, PotencyRatioDirection::FoldChangeBOverA);
    assert!(!updated_pc.include_parallelism_test, "switching ratio direction must preserve include_parallelism_test");
}

#[test]
fn mv_contrast_entries_follow_spec_level_numbering_after_reorder_and_exclusion() {
    use super::{fit_dataset_entries_for_contrasts, resolve_contrast_control_column};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CurveContrastFamily, DataSheet, LevelNumbering, LevelOrderKind, LevelOrderSpec, MultipleVariablesTable,
        ProjectDocument, SheetId, TableArchetype, VariableRole,
    };

    let mut doc = ProjectDocument::new("MvContrasts").unwrap();
    let mut mv = MultipleVariablesTable::new(3, 6).unwrap();
    mv.variables[0].title = String::from("Dose");
    mv.variables[1].title = String::from("Response");
    mv.variables[2].title = String::from("Group");
    mv.variables[2].role = VariableRole::Categorical;
    // Reorder table level_order AND exclude all rows of control group "WT" (simulating Dirty/FrozenStale).
    mv.variables[2].level_order =
        LevelOrderSpec { order: LevelOrderKind::Explicit(vec![String::from("DrugB"), String::from("DrugA"), String::from("WT")]), reversed: false };
    for (r, (x, y, grp, excluded)) in [
        (1.0, 10.0, "WT", true),
        (2.0, 20.0, "WT", true),
        (1.0, 30.0, "DrugA", false),
        (2.0, 40.0, "DrugA", false),
        (1.0, 50.0, "DrugB", false),
        (2.0, 60.0, "DrugB", false),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[0].cells[r] = Cell::number(x);
        let mut yc = Cell::number(y);
        yc.excluded = excluded;
        mv.variables[1].cells[r] = yc;
        mv.variables[2].cells[r] = Cell::text(grp);
    }
    doc.data_sheets.push(DataSheet::new("mv-1", "Assay", TableArchetype::MultipleVariables(mv)).unwrap());

    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.mv_x_columns = vec![0];
    nl.mv_y_column = Some(1);
    nl.mv_group_columns = vec![2];
    let mut spec = AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("mv-1"), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    spec.level_numbering = vec![LevelNumbering::single(2, vec![String::from("WT"), String::from("DrugA"), String::from("DrugB")])];

    let entries = fit_dataset_entries_for_contrasts(Some(&doc), &spec, &nl);
    assert_eq!(entries, vec![(0, String::from("WT")), (1, String::from("DrugA")), (2, String::from("DrugB"))]);
    assert_eq!(resolve_contrast_control_column(CurveContrastFamily::VsControl { control_dataset_index: 0 }, &entries), 0);
}

#[test]
fn mv_contrast_entries_reject_stale_level_numbering_when_y_cardinality_changes() {
    use super::fit_dataset_entries_for_contrasts;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, LevelNumbering, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype, VariableRole,
    };

    let mut doc = ProjectDocument::new("MvMultiY").unwrap();
    let mut mv = MultipleVariablesTable::new(4, 4).unwrap();
    mv.variables[0].title = String::from("Dose");
    mv.variables[1].title = String::from("RespA");
    mv.variables[2].title = String::from("RespB");
    mv.variables[3].title = String::from("Group");
    mv.variables[3].role = VariableRole::Categorical;
    for (r, (x, y1, y2, g)) in
        [(1.0, 10.0, 5.0, "WT"), (2.0, 20.0, 15.0, "WT"), (1.0, 30.0, 25.0, "KO"), (2.0, 40.0, 35.0, "KO")].into_iter().enumerate()
    {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(y1);
        mv.variables[2].cells[r] = Cell::number(y2);
        mv.variables[3].cells[r] = Cell::text(g);
    }
    doc.data_sheets.push(DataSheet::new("mv-1", "Assay", TableArchetype::MultipleVariables(mv)).unwrap());

    // 1. Stale 4-curve multi-Y level_numbering when draft was switched to single Y=1.
    let mut nl_single = NonlinearFitSpec::new("straight_line");
    nl_single.mv_x_columns = vec![0];
    nl_single.mv_y_column = Some(1);
    nl_single.mv_group_columns = vec![3];
    let mut spec_single =
        AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("mv-1"), AnalysisKind::NonlinearRegression(Box::new(nl_single.clone()))).unwrap();
    spec_single.level_numbering = vec![LevelNumbering {
        columns: vec![3],
        levels: vec![
            vec![String::from("WT"), String::from("__cb_y_0")],
            vec![String::from("KO"), String::from("__cb_y_0")],
            vec![String::from("WT"), String::from("__cb_y_1")],
            vec![String::from("KO"), String::from("__cb_y_1")],
        ],
    }];
    let entries_single = fit_dataset_entries_for_contrasts(Some(&doc), &spec_single, &nl_single);
    assert_eq!(entries_single.len(), 2, "single-Y draft must not expose phantom multi-Y contrast entries");

    // 2. Stale 2-curve single-Y level_numbering when draft was switched to multi-Y [1, 2].
    let mut nl_multi = NonlinearFitSpec::new("straight_line");
    nl_multi.mv_x_columns = vec![0];
    nl_multi.mv_y_columns = vec![1, 2];
    nl_multi.mv_group_columns = vec![3];
    let mut spec_multi =
        AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("mv-1"), AnalysisKind::NonlinearRegression(Box::new(nl_multi.clone()))).unwrap();
    spec_multi.level_numbering = vec![LevelNumbering::single(3, vec![String::from("WT"), String::from("KO")])];
    let entries_multi = fit_dataset_entries_for_contrasts(Some(&doc), &spec_multi, &nl_multi);
    assert_eq!(entries_multi.len(), 4, "multi-Y draft must not hide new Y curves behind stale single-Y numbering");
}
