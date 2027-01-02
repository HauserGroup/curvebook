//! Unit tests for transform modals state sync, kinetics preset patching, and draft preservation.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AsymmetricCiTransformPolicy, ErrorPropagationMode, MathTransformPreset, PharmacologyTransformPreset,
    TransformAnalysisSpec,
};

use super::transform_values::{apply_math_pharmacology_patch, apply_standalone_pharmacology_preset};
use super::{TransformModalsEguiState, commit_edit_transform_draft_if_needed, render_transform_modal, sync_transform_edit_state};
use crate::egui_shell::intents::{PendingUiIntents, UiIntent};
use crate::egui_shell::test_harness::EguiUnitHarness;

#[test]
fn kinetics_presets_clear_prior_xy_transforms_in_standalone_and_edit_modes() {
    for preset in [
        PharmacologyTransformPreset::LineweaverBurk,
        PharmacologyTransformPreset::EadieHofstee,
        PharmacologyTransformPreset::HanesWoolf,
        PharmacologyTransformPreset::Scatchard,
    ] {
        let mut state = TransformModalsEguiState {
            values: super::state::TransformValuesDraft {
                pharmacology_mode: true,
                standalone_x_preset: Some(String::from("neg_log_m_um")),
                standalone_y_preset: Some(String::from("log10")),
                ..Default::default()
            },
            ..TransformModalsEguiState::default()
        };
        apply_standalone_pharmacology_preset(&mut state, Some(preset), false);
        assert_eq!(state.values.standalone_pharmacology_preset, Some(preset));
        assert_eq!(state.values.standalone_x_preset, None, "{preset:?} must clear standalone_x_preset");
        assert_eq!(state.values.standalone_y_preset, None, "{preset:?} must clear standalone_y_preset");

        let mut draft = AnalysisSpec::new(
            "an-kinetics",
            "xy-1",
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                x_transform: Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 }),
                y_transform: Some(MathTransformPreset::Log10),
                error_propagation: ErrorPropagationMode::default(),
                pharmacology_preset: None,
                interchange_xy: false,
                zero_x_substitute: None,
                asymmetric_ci_policy: AsymmetricCiTransformPolicy::default(),
            }),
        )
        .expect("valid math spec");
        let mut intents = PendingUiIntents::default();
        apply_math_pharmacology_patch(Some(&mut draft), Some(preset), &mut intents);
        let AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, pharmacology_preset, .. }) = &draft.kind else {
            panic!("expected math transform spec");
        };
        assert_eq!(*pharmacology_preset, Some(preset));
        assert_eq!(*x_transform, None, "{preset:?} must clear draft x_transform");
        assert_eq!(*y_transform, None, "{preset:?} must clear draft y_transform");
        assert!(matches!(intents.intents().last(), Some(UiIntent::SetEditParamsDraft { .. })));
    }

    // Choosing `None` preserves user-selected X/Y transforms.
    let mut state = TransformModalsEguiState {
        values: super::state::TransformValuesDraft {
            standalone_x_preset: Some(String::from("neg_log_m_um")),
            standalone_y_preset: Some(String::from("log10")),
            ..Default::default()
        },
        ..TransformModalsEguiState::default()
    };
    apply_standalone_pharmacology_preset(&mut state, None, false);
    assert_eq!(state.values.standalone_x_preset.as_deref(), Some("neg_log_m_um"));
    assert_eq!(state.values.standalone_y_preset.as_deref(), Some("log10"));
}

#[test]
fn uis_1_h2_7_sync_transform_edit_state_hydrates_select_and_simulate() {
    use super::TransformModalKind;
    use crate::UiApp;
    use crate::dialogs_canvas::ActiveDialog;
    use crate::egui_shell::FrameInspectMeta;
    use curvebook_doc::{
        BaselineOperation, ColumnDesignHint, ColumnTable, DataSheet, DerivedColumnFormula, ProjectDocument, SheetId, SimulationNoise, TableArchetype,
        TableKind,
    };
    use curvebook_engine::Session;
    use serde_json::json;

    let mut doc = ProjectDocument::new("Transform Sync").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col.data_sets[0].title = String::from("Y1");
    col.data_sets[1].title = String::from("Y2");
    for r in 0..3 {
        col.data_sets[0].cells[r][0] = curvebook_doc::Cell::number((r + 1) as f64);
        col.data_sets[1].cells[r][0] = curvebook_doc::Cell::number(((r + 1) * 2) as f64);
    }
    let ds = DataSheet::new("ds-1", "Data", TableArchetype::Column(col)).unwrap();
    doc.add_data_sheet(ds).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let kind_sel = AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
        filter_formula: Some(String::from("Y1 > 0")),
        target_archetype: TableKind::Grouped,
        derived_columns: vec![DerivedColumnFormula::new("Ratio", "Y2 / Y1")],
        complete_rows_only: true,
        subject_column: None,
        row_title_column: None,
        contingency_count_column: None,
        include_variable_name_prefixes: false,
        roles: None,
    });
    app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-1", "kind": kind_sel })).unwrap();
    let sel_id = app.document().result_sheets[0].id.clone();

    let kind_sim = AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
        seed: 99,
        row_count: 25,
        replicates: 4,
        x_min: -8.0,
        x_max: -2.0,
        equation_id: String::from("log_agonist_vs_response_4pl"),
        parameters: vec![(String::from("Top"), 100.0)],
        noise: SimulationNoise::RelativePercent { cv_percent: 7.5 },
        simulation_mode: None,
    });
    app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-1", "kind": kind_sim })).unwrap();
    let sim_id = app.document().result_sheets[1].id.clone();

    let mut state = TransformModalsEguiState::default();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: sel_id.clone() };
    sync_transform_edit_state(&app, &mut state);
    assert_eq!(state.mv_filter.filter_formula_draft, "Y1 > 0");
    assert_eq!(state.extract.target_kind, Some(TableKind::Grouped));
    assert_eq!(state.mv_filter.derived_cols, vec![(String::from("Ratio"), String::from("Y2 / Y1"))]);

    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: sim_id };
    sync_transform_edit_state(&app, &mut state);
    assert_eq!(state.simulate.seed_draft, "99");
    assert_eq!(state.simulate.row_count_draft, "25");
    assert_eq!(state.simulate.replicates_draft, "4");
    assert_eq!(state.simulate.equation_id_draft, "log_agonist_vs_response_4pl");
    assert_eq!(state.simulate.noise_kind, 2);
    assert_eq!(state.simulate.noise_param_draft, "7.5");

    // Edit Target Table Format -> Column via real modal click and commit -> `complete_rows_only` must survive.
    let sel_rs = app.document().result_sheet(&sel_id).expect("sel rs").analysis.clone();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: sel_id.clone() };
    app.canvas_dialogs.edit_params.result_sheet_id = Some(sel_id.clone());
    app.canvas_dialogs.edit_params.pending_create = false;
    app.canvas_dialogs.edit_params.draft = Some(sel_rs);
    sync_transform_edit_state(&app, &mut state);
    state.active_tab = 3;
    let h = EguiUnitHarness::new(1280.0, 800.0);
    let mut t = 1.0_f64;
    let mut click_widget = |app: &UiApp, state: &mut TransformModalsEguiState, wid: &str| {
        let mut meta = FrameInspectMeta::default();
        for _ in 0..2 {
            t += 1.0;
            meta = h
                .run_with_input(h.raw_input_at(t, Vec::new()), |ui, tokens, m, intents| {
                    let _ = render_transform_modal(ui.ctx(), app, state, tokens, m, intents);
                })
                .meta;
        }
        let pos = meta.entries.iter().find(|e| e.widget_id == wid).unwrap_or_else(|| panic!("missing widget {wid}")).clipped_rect.center();
        let mut intents = PendingUiIntents::default();
        for down in [true, false] {
            t += 0.1;
            let res = h.run_with_input(h.pointer_button_input(pos, down, t), |ui, tokens, m, i| {
                let _ = render_transform_modal(ui.ctx(), app, state, tokens, m, i);
            });
            for intent in res.intents.intents() {
                intents.push(intent.clone());
            }
        }
        intents
    };
    let mut sel_intents = click_widget(&app, &mut state, "edit.transform.target_archetype.column");
    let saw_draft = sel_intents.intents().iter().any(|i| matches!(i, UiIntent::SetEditParamsDraft { .. }));
    assert!(saw_draft, "expected SetEditParamsDraft from clicking edit.transform.target_archetype.column, got {:?}", sel_intents.intents());
    sel_intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    let res_sel = sel_intents.commit_all_if_settled(&mut app, false);
    assert!(res_sel.first_error().is_none(), "commit failed: {res_sel:?}");
    let updated_sel = &app.document().result_sheet(&sel_id).expect("updated sel").analysis.kind;
    assert!(
        matches!(
            updated_sel,
            AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype: TableKind::Column, complete_rows_only: true, .. })
        ),
        "edited target_archetype and complete_rows_only=true must both persist, got {updated_sel:?}"
    );

    // Simulate with non-default `simulation_mode = Some(Column(...))`: edit seed and commit -> mode survives.
    let sim_mode = Some(curvebook_doc::SimulationMode::Column(curvebook_doc::ColumnSimulationSpec {
        column_means: vec![1.0, 2.0],
        within_sd: 0.5,
        ..Default::default()
    }));
    let kind_sim_col = AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
        seed: 99,
        row_count: 25,
        replicates: 4,
        x_min: -8.0,
        x_max: -2.0,
        equation_id: String::from("log_agonist_vs_response_4pl"),
        parameters: vec![(String::from("Top"), 100.0)],
        noise: SimulationNoise::RelativePercent { cv_percent: 7.5 },
        simulation_mode: sim_mode.clone(),
    });
    app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-1", "kind": kind_sim_col })).unwrap();
    let sim_col_id = app.document().result_sheets.last().expect("sim_col").id.clone();
    let sim_rs = app.document().result_sheet(&sim_col_id).expect("sim_col rs").analysis.clone();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: sim_col_id.clone() };
    app.canvas_dialogs.edit_params.result_sheet_id = Some(sim_col_id.clone());
    app.canvas_dialogs.edit_params.pending_create = false;
    app.canvas_dialogs.edit_params.draft = Some(sim_rs);
    sync_transform_edit_state(&app, &mut state);
    assert_eq!(state.simulate.seed_draft, "99");
    assert_eq!(state.simulate.row_count_draft, "25");
    assert_eq!(state.simulate.replicates_draft, "4");
    assert_eq!(state.simulate.equation_id_draft, "log_agonist_vs_response_4pl");
    assert_eq!(state.simulate.noise_kind, 2);
    assert_eq!(state.simulate.noise_param_draft, "7.5");

    state.simulate.seed_draft = String::from("123");
    let mut sim_intents = PendingUiIntents::default();
    assert!(commit_edit_transform_draft_if_needed(
        &app,
        app.document().data_sheet(&SheetId::new("ds-1")),
        TransformModalKind::Simulate,
        &mut state,
        &mut sim_intents,
    ));
    sim_intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    let res_sim = sim_intents.commit_all_if_settled(&mut app, false);
    assert!(res_sim.first_error().is_none(), "sim commit failed: {res_sim:?}");
    let updated_sim = &app.document().result_sheet(&sim_col_id).expect("updated sim").analysis.kind;
    assert!(
        matches!(
            updated_sim,
            AnalysisKind::Transform(TransformAnalysisSpec::Simulate { seed: 123, simulation_mode: m, .. }) if m == &sim_mode
        ),
        "edited seed=123 and non-default simulation_mode must both persist, got {updated_sim:?}"
    );

    // RemoveBaseline with `retain_unselected_columns = true`: edit operation and commit -> retain survives.
    let kind_rb = AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
        baseline_columns: vec![0],
        operation: BaselineOperation::Difference,
        baseline_kind: None,
        retain_unselected_columns: true,
    });
    app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-1", "kind": kind_rb })).unwrap();
    let rb_id = app.document().result_sheets.last().expect("rb").id.clone();
    let rb_rs = app.document().result_sheet(&rb_id).expect("rb rs").analysis.clone();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: rb_id.clone() };
    app.canvas_dialogs.edit_params.result_sheet_id = Some(rb_id.clone());
    app.canvas_dialogs.edit_params.pending_create = false;
    app.canvas_dialogs.edit_params.draft = Some(rb_rs);
    sync_transform_edit_state(&app, &mut state);
    let mut rb_intents = click_widget(&app, &mut state, "edit.transform.baseline_operation.ratio");
    rb_intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    let res_rb = rb_intents.commit_all_if_settled(&mut app, false);
    assert!(res_rb.first_error().is_none(), "rb commit failed: {res_rb:?}");
    let updated_rb = &app.document().result_sheet(&rb_id).expect("updated rb").analysis.kind;
    assert!(
        matches!(
            updated_rb,
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                operation: BaselineOperation::Ratio,
                retain_unselected_columns: true,
                ..
            })
        ),
        "edited operation=Ratio and retain_unselected_columns=true must both persist, got {updated_rb:?}"
    );
}

#[test]
fn resolve_effective_modal_kind_and_role_pruning() {
    use curvebook_doc::{ExtractColumnRef, ExtractRoleBindings, TableKind};

    use super::helpers::prune_roles_for_target;
    use super::state::GroupedSubcolRoleMode;
    use super::{TransformModalKind, resolve_effective_modal_kind};

    let filter_kind = AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
        filter_formula: None,
        target_archetype: TableKind::Grouped,
        derived_columns: Vec::new(),
        complete_rows_only: false,
        subject_column: None,
        row_title_column: None,
        contingency_count_column: None,
        include_variable_name_prefixes: false,
        roles: None,
    });
    assert_eq!(resolve_effective_modal_kind(Some(&filter_kind), None), TransformModalKind::MvFilterAndTransform);

    let empty_roles_kind = AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
        filter_formula: None,
        target_archetype: TableKind::Xy,
        derived_columns: Vec::new(),
        complete_rows_only: false,
        subject_column: None,
        row_title_column: None,
        contingency_count_column: None,
        include_variable_name_prefixes: false,
        roles: Some(ExtractRoleBindings::default()),
    });
    assert_eq!(resolve_effective_modal_kind(Some(&empty_roles_kind), None), TransformModalKind::MvFilterAndTransform);

    let roles_kind = AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
        filter_formula: None,
        target_archetype: TableKind::Xy,
        derived_columns: Vec::new(),
        complete_rows_only: true,
        subject_column: None,
        row_title_column: None,
        contingency_count_column: None,
        include_variable_name_prefixes: true,
        roles: Some(ExtractRoleBindings {
            x: Some(ExtractColumnRef::Name(String::from("Dose"))),
            response: Some(ExtractColumnRef::Name(String::from("Response"))),
            ..Default::default()
        }),
    });
    assert_eq!(resolve_effective_modal_kind(Some(&roles_kind), None), TransformModalKind::ExtractAndRearrange);

    let mut roles = ExtractRoleBindings {
        x: Some(ExtractColumnRef::Name(String::from("Dose"))),
        response: Some(ExtractColumnRef::Name(String::from("Response"))),
        group: Some(ExtractColumnRef::Name(String::from("Arm"))),
        replicate: Some(ExtractColumnRef::Name(String::from("Rep"))),
        ..Default::default()
    };
    let mut mode = GroupedSubcolRoleMode::None;
    prune_roles_for_target(&mut roles, &mut mode, TableKind::Grouped);
    assert_eq!(roles.x, None);
    assert_eq!(roles.group, None);
    assert_eq!(roles.response, Some(ExtractColumnRef::Name(String::from("Response"))));
    assert_eq!(roles.replicate, Some(ExtractColumnRef::Name(String::from("Rep"))));
    assert_eq!(mode, GroupedSubcolRoleMode::Replicate);

    prune_roles_for_target(&mut roles, &mut mode, TableKind::Column);
    assert_eq!(roles.replicate, None);
    assert_eq!(roles.response, Some(ExtractColumnRef::Name(String::from("Response"))));
    assert_eq!(mode, GroupedSubcolRoleMode::None);
}

#[test]
fn extract_preview_applies_filter_derived_response_and_complete_rows() {
    use super::extract::evaluate_extract_preview_and_validation;
    use curvebook_doc::{Cell, DataSheet, ExtractColumnRef, ExtractRoleBindings, MultipleVariablesTable, ProjectDocument, TableArchetype, TableKind};

    let mut mv = MultipleVariablesTable::new(2, 3).unwrap();
    mv.variables[0].title = "Dose".into();
    mv.variables[0].cells = [1.0, 2.0, 3.0].into_iter().map(Cell::number).collect();
    mv.variables[1].title = "Response".into();
    mv.variables[1].cells = vec![Cell::number(10.0), Cell::empty(), Cell::number(30.0)].into();
    let mut doc = ProjectDocument::new("Preview").unwrap();
    doc.add_data_sheet(DataSheet::new("source", "Source", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let source = doc.data_sheets.first();
    let mut state = TransformModalsEguiState {
        mv_filter: super::state::MvFilterDraft {
            filter_formula_draft: "Dose < 3".into(),
            derived_cols: vec![("Adjusted".into(), "Response * 2".into())],
            ..Default::default()
        },
        extract: super::state::ExtractRearrangeDraft {
            roles: ExtractRoleBindings {
                x: Some(ExtractColumnRef::Name("Dose".into())),
                response: Some(ExtractColumnRef::Name("Adjusted".into())),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let preview = evaluate_extract_preview_and_validation(source, &doc, None, &state, TableKind::Xy).unwrap().unwrap();
    assert_eq!((preview.row_count, preview.dataset_names_sample), (2, vec!["Adjusted".to_owned()]));
    state.extract.complete_rows_only = true;
    let complete = evaluate_extract_preview_and_validation(source, &doc, None, &state, TableKind::Xy).unwrap().unwrap();
    assert_eq!((complete.row_count, complete.dataset_names_sample), (1, vec!["Adjusted".to_owned()]));
}

#[test]
fn issue_cb911_standalone_remove_baseline_keeps_add_and_multiply() {
    use curvebook_doc::{BaselineOperation, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};

    use super::{TransformModalKind, build_standalone_transform_params};
    use crate::UiApp;

    let mut doc = ProjectDocument::new("Baseline").unwrap();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    doc.add_data_sheet(DataSheet::new("ds-1", "Data", TableArchetype::Column(col)).unwrap()).unwrap();
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let ds = app.document().data_sheets[0].clone();
    for op in [
        BaselineOperation::Difference,
        BaselineOperation::Ratio,
        BaselineOperation::PercentChange,
        BaselineOperation::FractionalChange,
        BaselineOperation::Add,
        BaselineOperation::Multiply,
    ] {
        let mut state = TransformModalsEguiState::default();
        state.baseline.op = op;
        let params = build_standalone_transform_params(&app, &ds, TransformModalKind::RemoveBaseline, &state).unwrap();
        let parsed: BaselineOperation = serde_json::from_value(params["operation"].clone()).unwrap();
        assert_eq!(parsed, op, "operation {op:?} must round-trip, got {params}");
    }
}

#[test]
fn math_preset_slug_round_trip_preserves_arcsin_sqrt_and_molar_factors() {
    use super::transform_values::{math_preset_to_slug, parse_math_slug};

    let cases = [
        (MathTransformPreset::Log10, "log10"),
        (MathTransformPreset::Ln, "ln"),
        (MathTransformPreset::Log2, "log2"),
        (MathTransformPreset::Exp10, "exp10"),
        (MathTransformPreset::Exp, "exp"),
        (MathTransformPreset::Reciprocal, "reciprocal"),
        (MathTransformPreset::Sqrt, "sqrt"),
        (MathTransformPreset::Square, "square"),
        (MathTransformPreset::Logit, "logit"),
        (MathTransformPreset::Probit, "probit"),
        (MathTransformPreset::ArcsinSqrt, "arcsin_sqrt"),
        (MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1.0 }, "log_m_m"),
        (MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-3 }, "log_m_mm"),
        (MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-6 }, "log_m_um"),
        (MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-9 }, "log_m_nm"),
        (MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-12 }, "log_m_pm"),
        (MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1.0 }, "neg_log_m_m"),
        (MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-3 }, "neg_log_m_mm"),
        (MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 }, "neg_log_m_um"),
        (MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-9 }, "neg_log_m_nm"),
        (MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-12 }, "neg_log_m_pm"),
    ];
    for (preset, expected_slug) in cases {
        let slug = math_preset_to_slug(preset);
        assert_eq!(slug, expected_slug, "preset {preset:?} slug mismatch");
        assert_eq!(parse_math_slug(&slug), Some(preset), "slug `{slug}` must round-trip to {preset:?}");
    }
}

#[test]
fn sync_transform_edit_state_distinguishes_nonzero_fixed_normalize_anchor() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, NormalizeAnchor, ProjectDocument, ResultSheet, SheetId, TransformAnalysisSpec};
    use curvebook_engine::Session;

    use super::sync_transform_edit_state;
    use crate::UiApp;
    use crate::dialogs_canvas::ActiveDialog;

    let mut doc = ProjectDocument::new("Norm").unwrap();
    let rs_zero_id = SheetId::new("res-zero");
    let rs_custom_id = SheetId::new("res-custom");
    doc.result_sheets.push(
        ResultSheet::new(
            AnalysisSpec::new(
                rs_zero_id.as_str(),
                "ds-1",
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(0.0),
                    hundred_anchor: NormalizeAnchor::ColumnMax,
                    output_percent: true,
                    per_data_set: true,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    );
    doc.result_sheets.push(
        ResultSheet::new(
            AnalysisSpec::new(
                rs_custom_id.as_str(),
                "ds-1",
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(42.0),
                    hundred_anchor: NormalizeAnchor::FixedValue(100.0),
                    output_percent: true,
                    per_data_set: true,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    );

    let mut app = UiApp::from_session(Session::from_document(doc));
    let mut state = TransformModalsEguiState::default();

    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: rs_zero_id };
    sync_transform_edit_state(&app, &mut state);
    assert_eq!(state.normalize.zero_idx, Some(2));
    assert_eq!(state.normalize.hundred_idx, Some(0));

    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: rs_custom_id };
    sync_transform_edit_state(&app, &mut state);
    assert_eq!(state.normalize.zero_idx, Some(3), "non-zero FixedValue must select Custom value radio, not Fixed 0.0");
    assert_eq!(state.normalize.zero_custom_draft, "42");
    assert_eq!(state.normalize.hundred_idx, Some(3), "custom FixedValue 100% anchor must select Custom value radio");
    assert_eq!(state.normalize.hundred_custom_draft, "100");
}

#[test]
fn prune_rows_buttons_meet_24pt_floor_and_mv_filter_records_predicates_with_delete() {
    use curvebook_doc::{DataSheet, MultipleVariablesTable, ProjectDocument, TableArchetype};
    use curvebook_engine::Session;

    use super::{TransformModalKind, render_transform_modal};
    use crate::UiApp;

    let mut doc = ProjectDocument::new("Transform Hygiene").unwrap();
    let mv = MultipleVariablesTable::new(2, 4).unwrap();
    doc.add_data_sheet(DataSheet::new("mv-1", "MV Table", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let app = UiApp::from_session(Session::from_document(doc));
    let h = EguiUnitHarness::new(900.0, 680.0);

    // Prune Rows: minus/plus buttons must meet 24x24 pt WCAG floor.
    let mut prune_state = TransformModalsEguiState {
        open_kind: Some(TransformModalKind::PruneRows),
        target_sheet_id: Some(curvebook_doc::SheetId::new("mv-1")),
        ..Default::default()
    };
    let prune_meta = h
        .run(|ui, tokens, meta, intents| {
            let _ = render_transform_modal(ui.ctx(), &app, &mut prune_state, tokens, meta, intents);
        })
        .meta;
    for wid in ["edit.transform.prune.every_k.minus", "edit.transform.prune.every_k.plus"] {
        let e = prune_meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("expected `{wid}`"));
        assert!(e.clipped_rect.width() >= 24.0 && e.clipped_rect.height() >= 24.0, "`{wid}` rect {:?} must be >= 24x24 pt", e.clipped_rect);
    }
    // At minimum bound k=1, minus button must be disabled with explicit disabled_reason.
    prune_state.transpose_prune.prune_every_k_rows = 1;
    prune_state.transpose_prune.prune_every_k_draft = String::from("1");
    let prune_meta_min = h
        .run(|ui, tokens, meta, intents| {
            let _ = render_transform_modal(ui.ctx(), &app, &mut prune_state, tokens, meta, intents);
        })
        .meta;
    let minus_min = prune_meta_min.find_by_widget_id("edit.transform.prune.every_k.minus").expect("minus at k=1");
    assert!(!minus_min.enabled, "minus button must be disabled at k=1");
    assert!(minus_min.disabled_reason.is_some(), "disabled minus button must carry an explicit disabled_reason");

    // MV Filter: Add Filter Rule and per-row predicate controls + Remove button must be recorded.
    let mut f_state = TransformModalsEguiState {
        open_kind: Some(TransformModalKind::MvFilterAndTransform),
        target_sheet_id: Some(curvebook_doc::SheetId::new("mv-1")),
        ..Default::default()
    };
    let _ = h.run(|ui, tokens, meta, intents| {
        let _ = render_transform_modal(ui.ctx(), &app, &mut f_state, tokens, meta, intents);
    });
    f_state.active_tab = 1;
    f_state.mv_filter.filter_rows.push(super::state::MvFilterPredicateRow {
        left_col: 0,
        op: String::from(">"),
        right_value_or_col: String::from("5"),
        compare_variable: false,
    });
    let f_meta = h
        .run(|ui, tokens, meta, intents| {
            let _ = render_transform_modal(ui.ctx(), &app, &mut f_state, tokens, meta, intents);
        })
        .meta;
    for wid in [
        "edit.transform.mv_filter.add_rule",
        "edit.transform.mv_filter.row.0.col",
        "edit.transform.mv_filter.row.0.op.0",
        "edit.transform.mv_filter.row.0.value",
        "edit.transform.mv_filter.row.0.build",
        "edit.transform.mv_filter.row.0.remove",
    ] {
        assert!(f_meta.find_by_widget_id(wid).is_some(), "MV Filter must record `{wid}` in FrameInspectMeta");
    }
}

#[test]
fn h2_transform_modal_exposes_method_reference_and_alert_validation_error() {
    use super::TransformModalKind;
    use crate::UiApp;
    use crate::egui_shell::FrameInspectMeta;
    use curvebook_doc::{DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;

    let mut doc = ProjectDocument::new("H2 Transform Test").unwrap();
    let xy = XyTable::new(SubcolumnMode::RawReplicates(1), 1, 3).unwrap();
    doc.add_data_sheet(DataSheet::new("ds-xy", "XY", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let app = UiApp::from_session(Session::from_document(doc));
    let mut state = TransformModalsEguiState {
        open_kind: Some(TransformModalKind::TransformValues),
        values: super::state::TransformValuesDraft {
            standalone_y_preset: Some(String::from("divide_k")),
            constant_k_draft: String::from("0"),
            ..Default::default()
        },
        ..TransformModalsEguiState::default()
    };

    let h = EguiUnitHarness::new(1280.0, 800.0);
    h.ctx.enable_accesskit();
    h.tokens.apply_to_ctx(&h.ctx);
    let mut meta = FrameInspectMeta::default();
    let mut ak_update = None;
    for pass in 0..3 {
        if pass == 1 {
            state.values.standalone_y_preset = Some(String::from("divide_k"));
            state.values.constant_k_draft = String::from("0");
        }
        let res = h.run(|ui, tokens, m, intents| {
            let _ = render_transform_modal(ui.ctx(), &app, &mut state, tokens, m, intents);
        });
        meta = res.meta;
        ak_update = res.accesskit_update;
    }

    assert!(meta.find_by_widget_id("dialog.button.method_ref").is_some(), "H2: transform modal must expose Method Reference button");
    let err_entry = meta.find_by_widget_id("edit.transform.validation_error").expect("H2: division by K=0 must render inline error");
    assert_eq!(err_entry.role, "alert");
    let ak_err = ak_update
        .as_ref()
        .expect("accesskit")
        .nodes
        .iter()
        .find(|(id, _)| *id == err_entry.accesskit_id)
        .map(|(_, n)| n)
        .expect("validation alert AccessKit node");
    assert_eq!(ak_err.role(), egui::accesskit::Role::Alert);
    assert_eq!(ak_err.live(), Some(egui::accesskit::Live::Polite));
}

#[test]
fn removing_a_filter_rule_updates_the_formula_and_custom_zero_anchor_is_shown() {
    use curvebook_doc::{DataSheet, MultipleVariablesTable, NormalizeAnchor, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;

    use super::TransformModalKind;
    use crate::UiApp;
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};

    let mut doc = ProjectDocument::new("Filter").unwrap();
    let mv = MultipleVariablesTable::new(2, 4).unwrap();
    doc.add_data_sheet(DataSheet::new("mv-1", "MV Table", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let h = EguiUnitHarness::new(900.0, 680.0);
    let frame = |app: &UiApp, state: &mut TransformModalsEguiState, events: Vec<egui::Event>| {
        let mut raw = h.raw_input();
        raw.events = events;
        h.run_with_input(raw, |ui, tokens, meta, intents| {
            let _ = render_transform_modal(ui.ctx(), app, state, tokens, meta, intents);
        })
    };
    let click = |app: &UiApp, state: &mut TransformModalsEguiState, wid: &str| {
        let pos = frame(app, state, Vec::new()).meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("`{wid}`")).clipped_rect.center();
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let _ = frame(app, state, vec![egui::Event::PointerMoved(pos), button(true)]);
        let _ = frame(app, state, vec![button(false)]);
    };
    let rule = |value: &str| super::state::MvFilterPredicateRow {
        left_col: 0,
        op: String::from(">"),
        right_value_or_col: String::from(value),
        compare_variable: false,
    };

    let mut state = TransformModalsEguiState {
        open_kind: Some(TransformModalKind::MvFilterAndTransform),
        target_sheet_id: Some(SheetId::new("mv-1")),
        ..Default::default()
    };
    let _ = frame(&app, &mut state, Vec::new());
    state.active_tab = 1;
    state.mv_filter.filter_rows = vec![rule("5"), rule("9")];
    click(&app, &mut state, "edit.transform.mv_filter.row.0.build");
    assert!(state.mv_filter.filter_formula_draft.contains("> 5 && "), "{}", state.mv_filter.filter_formula_draft);
    click(&app, &mut state, "edit.transform.mv_filter.row.0.remove");
    assert!(!state.mv_filter.filter_formula_draft.contains("> 5"), "{}", state.mv_filter.filter_formula_draft);
    assert!(state.mv_filter.filter_formula_draft.ends_with("> 9"));
    click(&app, &mut state, "edit.transform.mv_filter.row.0.remove");
    assert_eq!(state.mv_filter.filter_formula_draft, "", "removing the last rule must clear the filter");

    // A formula written by hand is kept, and the dialog says that it differs from the rules.
    state.mv_filter.filter_rows = vec![rule("5"), rule("9")];
    state.mv_filter.filter_formula_draft = String::from("[Variable 1] < 2");
    click(&app, &mut state, "edit.transform.mv_filter.row.0.remove");
    assert_eq!(state.mv_filter.filter_formula_draft, "[Variable 1] < 2");
    assert!(frame(&app, &mut state, Vec::new()).meta.find_by_widget_id("edit.transform.mv_filter.formula_differs").is_some());

    // Normalize hydrates Custom fixed value into an editable input, and names a Hooked anchor as read-only Custom.
    let spec = AnalysisSpec::new(
        "res-norm",
        "mv-1",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::Hooked(curvebook_doc::HookSource::InfoConstant {
                info_sheet_id: None,
                constant_name: String::from("Blank"),
            }),
            hundred_anchor: NormalizeAnchor::FixedValue(42.0),
            output_percent: true,
            per_data_set: true,
        }),
    )
    .unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-norm") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec), ..Default::default() };
    let mut norm = TransformModalsEguiState::default();
    let _ = frame(&app, &mut norm, Vec::new());
    let texts = frame(&app, &mut norm, Vec::new()).texts();
    assert!(texts.iter().any(|t| t == "(Custom: Linked constant (Info Sheet: Blank))"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "42"), "{texts:?}");
}

#[test]
fn cb_1915_and_cb_1916_pharmacology_clears_k_op_and_simulate_keeps_mode() {
    use super::simulate::validate_and_build_simulate_spec;
    use super::state::{ConstantKOp, TransformModalsEguiState};
    use super::transform_values::apply_standalone_pharmacology_preset;
    use curvebook_doc::{PharmacologyTransformPreset, SimulationMode};

    // CB-1915: Selecting a pharmacology preset clears any prior selected_k_op so Y*K does not re-apply on OK.
    let mut st = TransformModalsEguiState::default();
    st.values.selected_k_op = Some(ConstantKOp::Multiply);
    st.values.constant_k_draft = String::from("2");
    apply_standalone_pharmacology_preset(&mut st, Some(PharmacologyTransformPreset::LineweaverBurk), true);
    assert_eq!(st.values.selected_k_op, None);
    assert_eq!(st.values.standalone_pharmacology_preset, Some(PharmacologyTransformPreset::LineweaverBurk));

    // CB-1916: validate_and_build_simulate_spec preserves Column / Contingency2x2 simulation_mode even with empty equation_id.
    let mut sim_st = TransformModalsEguiState::default();
    let mode = Some(SimulationMode::Contingency2x2(curvebook_doc::ContingencySimulationSpec::default()));
    sim_st.simulate.simulation_mode = mode.clone();
    sim_st.simulate.equation_id_draft.clear();
    sim_st.simulate.x_min_draft = String::from("0");
    sim_st.simulate.x_max_draft = String::from("0");
    let built = validate_and_build_simulate_spec(&sim_st, &crate::i18n::LocalePreset::for_locale("en"), None).expect("valid 2x2 sim");
    assert!(matches!(built, TransformAnalysisSpec::Simulate { simulation_mode: m, .. } if m == mode));
}

#[test]
fn michaelis_menten_simulation_preset_covers_only_possible_concentrations() {
    use super::simulate::{choose_simulate_preset, validate_and_build_simulate_spec};

    let preset = crate::i18n::LocalePreset::for_locale("en");
    let mut state = TransformModalsEguiState::default();
    choose_simulate_preset(&mut state.simulate, "michaelis_menten", &preset);
    let TransformAnalysisSpec::Simulate { x_min, x_max, .. } = validate_and_build_simulate_spec(&state, &preset, None).expect("spec") else {
        panic!("expected a simulation spec");
    };
    // The log-dose default of -9..-3 also passes through x = -Km, where the model is undefined.
    assert!(x_min >= 0.0 && x_max > x_min, "X range {x_min}..{x_max}");

    // Going back restores the untouched log-dose range; a range typed by the user is kept.
    choose_simulate_preset(&mut state.simulate, "hill_4pl", &preset);
    assert_eq!((state.simulate.x_min_draft.as_str(), state.simulate.x_max_draft.as_str()), ("-9", "-3"));
    state.simulate.x_min_draft = String::from("1");
    choose_simulate_preset(&mut state.simulate, "michaelis_menten", &preset);
    assert_eq!((state.simulate.x_min_draft.as_str(), state.simulate.x_max_draft.as_str()), ("1", "-3"));
}

#[test]
fn normalize_modal_supports_custom_fixed_control_column_validation_and_hooked_preservation() {
    use curvebook_doc::{
        Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, HookSource, NormalizeAnchor, ProjectDocument, SheetId, TableArchetype,
    };
    use curvebook_engine::Session;

    use super::{TransformModalKind, build_standalone_transform_params};
    use crate::UiApp;
    use crate::dialogs_canvas::ActiveDialog;

    let mut doc = ProjectDocument::new("Norm Parity").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 3).unwrap();
    col.data_sets[0].title = String::from("Blank");
    col.data_sets[1].title = String::from("MaxCtrl");
    col.data_sets[2].title = String::from("Sample");
    for (c, vals) in [(0, [10.0, 10.0, 10.0]), (1, [110.0, 110.0, 110.0]), (2, [35.0, 60.0, 85.0])] {
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-1", "Assay", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let ds = app.document().data_sheets[0].clone();

    // 1. Standalone Custom fixed values -> executes and rescales accurately.
    let mut st = TransformModalsEguiState::default();
    st.normalize.zero_idx = Some(3);
    st.normalize.zero_custom_draft = String::from("10");
    st.normalize.hundred_idx = Some(3);
    st.normalize.hundred_custom_draft = String::from("110");
    let params_fixed = build_standalone_transform_params(&app, &ds, TransformModalKind::Normalize, &st).expect("fixed params");
    app.execute_command("transform.run", params_fixed).expect("run fixed normalize");
    let res_fixed = app.document().result_sheets.last().expect("fixed res");
    assert!(matches!(
        &res_fixed.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(z),
            hundred_anchor: NormalizeAnchor::FixedValue(h),
            ..
        }) if (*z - 10.0).abs() < 1e-12 && (*h - 110.0).abs() < 1e-12
    ));
    let sample_row1 = res_fixed.analyzable_data.as_ref().unwrap().cell(CellCoord::new(1, 2, 0)).unwrap().active_number().unwrap();
    assert!((sample_row1 - 50.0).abs() < 1e-9, "expected 50%, got {sample_row1}");

    // 2. Standalone ControlColumnMean for both 0% (Blank) and 100% (MaxCtrl).
    st.normalize.zero_idx = Some(4);
    st.normalize.zero_control_col = 0;
    st.normalize.hundred_idx = Some(4);
    st.normalize.hundred_control_col = 1;
    let params_ctrl = build_standalone_transform_params(&app, &ds, TransformModalKind::Normalize, &st).expect("ctrl params");
    app.execute_command("transform.run", params_ctrl).expect("run ctrl normalize");
    let res_ctrl = app.document().result_sheets.last().expect("ctrl res");
    assert!(matches!(
        &res_ctrl.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::ControlColumnMean { column: 0 },
            hundred_anchor: NormalizeAnchor::ControlColumnMean { column: 1 },
            ..
        })
    ));
    let sample_row0 = res_ctrl.analyzable_data.as_ref().unwrap().cell(CellCoord::new(0, 2, 0)).unwrap().active_number().unwrap();
    assert!((sample_row0 - 25.0).abs() < 1e-9, "expected 25%, got {sample_row0}");

    // 3. Validation rejects non-finite/invalid custom input, zero-span fixed anchors, and identical control columns.
    st.normalize.zero_idx = Some(3);
    st.normalize.zero_custom_draft = String::from("NaN");
    assert!(build_standalone_transform_params(&app, &ds, TransformModalKind::Normalize, &st).is_err());
    st.normalize.zero_custom_draft = String::from("50");
    st.normalize.hundred_idx = Some(3);
    st.normalize.hundred_custom_draft = String::from("50");
    assert!(build_standalone_transform_params(&app, &ds, TransformModalKind::Normalize, &st).unwrap_err().contains("zero span"));
    st.normalize.zero_idx = Some(2); // Fixed 0.0
    st.normalize.hundred_custom_draft = String::from("0");
    assert!(build_standalone_transform_params(&app, &ds, TransformModalKind::Normalize, &st).unwrap_err().contains("zero span"));
    st.normalize.zero_idx = Some(4);
    st.normalize.zero_control_col = 1;
    st.normalize.hundred_idx = Some(4);
    st.normalize.hundred_control_col = 1;
    assert!(build_standalone_transform_params(&app, &ds, TransformModalKind::Normalize, &st).unwrap_err().contains("same control column"));

    // 4. Edit-params preserves Hooked 0% anchor while editing 100% anchor to ControlColumnMean.
    let hooked_anchor = NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: None, constant_name: String::from("MinPlate") });
    let hooked_spec = AnalysisSpec::new(
        "res-hooked",
        "ds-1",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: hooked_anchor.clone(),
            hundred_anchor: NormalizeAnchor::ColumnMax,
            output_percent: true,
            per_data_set: true,
        }),
    )
    .unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-hooked") };
    app.canvas_dialogs.edit_params.draft = Some(hooked_spec);
    let mut edit_st = TransformModalsEguiState::default();
    sync_transform_edit_state(&app, &mut edit_st);
    assert_eq!(edit_st.normalize.zero_idx, None);
    assert_eq!(edit_st.normalize.hundred_idx, Some(0));
    edit_st.normalize.hundred_idx = Some(4);
    edit_st.normalize.hundred_control_col = 1;
    let mut intents = PendingUiIntents::default();
    assert!(commit_edit_transform_draft_if_needed(&app, Some(&ds), TransformModalKind::Normalize, &mut edit_st, &mut intents));
    let Some(UiIntent::SetEditParamsDraft { spec }) = intents.intents().last() else {
        panic!("expected SetEditParamsDraft");
    };
    assert!(matches!(
        &spec.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor,
            hundred_anchor: NormalizeAnchor::ControlColumnMean { column: 1 },
            ..
        }) if *zero_anchor == hooked_anchor
    ));
}

#[test]
fn remove_baseline_modal_roundtrips_all_baseline_kinds_ops_retain_and_validations() {
    use curvebook_doc::{
        BaselineKind, BaselineOperation, Cell, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype,
        XyTable,
    };
    use curvebook_engine::Session;

    use super::state::BaselineSourceMode;
    use super::{TransformModalKind, build_standalone_transform_params};
    use crate::UiApp;
    use crate::dialogs_canvas::ActiveDialog;

    let mut doc = ProjectDocument::new("RemoveBaseline Parity").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 4, 5).unwrap();
    for r in 0..5 {
        xy.set_x_cell(r, Cell::number(r as f64)).unwrap();
        for (c, ds) in xy.data_sets.iter_mut().enumerate() {
            ds.cells[r][0] = Cell::number((r + 1) as f64 * 10.0 + c as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("xy-1", "XY 4col", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let col3 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    doc.add_data_sheet(DataSheet::new("col-3", "Col 3col", TableArchetype::Column(col3)).unwrap()).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let xy_ds = app.document().data_sheet(&SheetId::new("xy-1")).unwrap().clone();

    let cases: &[(BaselineSourceMode, BaselineOperation, bool, Option<BaselineKind>)] = &[
        (BaselineSourceMode::ColumnsRowWise, BaselineOperation::Difference, false, None),
        (BaselineSourceMode::ColumnsMean, BaselineOperation::Add, true, Some(BaselineKind::ColumnsMean(vec![0]))),
        (BaselineSourceMode::RowRangeMean, BaselineOperation::Multiply, false, Some(BaselineKind::RowRangeMean { start_row: 0, end_row: 2 })),
        (BaselineSourceMode::Constant, BaselineOperation::Ratio, true, Some(BaselineKind::Constant(5.0))),
        (
            BaselineSourceMode::FirstAndLastLinear,
            BaselineOperation::PercentChange,
            false,
            Some(BaselineKind::FirstAndLastLinear { first_k: 2, last_k: 2 }),
        ),
        (BaselineSourceMode::OlsLinearWithX, BaselineOperation::FractionalChange, true, Some(BaselineKind::OlsLinearWithX { first_k: 2, last_k: 2 })),
        (BaselineSourceMode::PairedEveryOtherColumn, BaselineOperation::Difference, true, Some(BaselineKind::PairedEveryOtherColumn)),
    ];

    for (mode, op, retain, expected_kind) in cases {
        let mut st = TransformModalsEguiState::default();
        st.baseline.source_mode = *mode;
        st.baseline.cols = vec![0];
        st.baseline.start_row_draft = String::from("1");
        st.baseline.end_row_draft = String::from("3");
        st.baseline.constant_draft = String::from("5");
        st.baseline.first_k_draft = String::from("2");
        st.baseline.last_k_draft = String::from("2");
        st.baseline.op = *op;
        st.baseline.retain_unselected_columns = *retain;

        let params = build_standalone_transform_params(&app, &xy_ds, TransformModalKind::RemoveBaseline, &st).expect("rb params");
        app.execute_command("transform.run", params).unwrap_or_else(|e| panic!("run {mode:?} failed: {e}"));
        let rs = app.document().result_sheets.last().expect("rb result");
        let AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { operation, baseline_kind, retain_unselected_columns, .. }) =
            &rs.analysis.kind
        else {
            panic!("expected RemoveBaseline");
        };
        assert_eq!(*operation, *op);
        assert_eq!(baseline_kind, expected_kind);
        assert_eq!(*retain_unselected_columns, *retain);

        // Verify edit-params hydration restores exact mode, fields, op, and retain flag.
        let (rs_id, rs_analysis) = (rs.id.clone(), rs.analysis.clone());
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: rs_id };
        app.canvas_dialogs.edit_params.draft = Some(rs_analysis);
        let mut edit_st = TransformModalsEguiState::default();
        sync_transform_edit_state(&app, &mut edit_st);
        assert_eq!(edit_st.baseline.source_mode, *mode);
        assert_eq!(edit_st.baseline.op, *op);
        assert_eq!(edit_st.baseline.retain_unselected_columns, *retain);
    }

    // Validation catches inverted/OOB row range and non-finite constant.
    let mut bad = TransformModalsEguiState::default();
    bad.baseline.source_mode = BaselineSourceMode::RowRangeMean;
    bad.baseline.start_row_draft = String::from("4");
    bad.baseline.end_row_draft = String::from("2");
    assert!(build_standalone_transform_params(&app, &xy_ds, TransformModalKind::RemoveBaseline, &bad).is_err());
    bad.baseline.start_row_draft = String::from("1");
    bad.baseline.end_row_draft = String::from("99");
    assert!(build_standalone_transform_params(&app, &xy_ds, TransformModalKind::RemoveBaseline, &bad).is_err());
    bad.baseline.source_mode = BaselineSourceMode::Constant;
    bad.baseline.constant_draft = String::from("not_a_number");
    assert!(build_standalone_transform_params(&app, &xy_ds, TransformModalKind::RemoveBaseline, &bad).is_err());

    // Non-XY odd-column sheet disables OlsLinearWithX and PairedEveryOtherColumn with explicit disabled_reason.
    app.canvas_dialogs.active_dialog = ActiveDialog::None;
    let mut ui_st = TransformModalsEguiState {
        open_kind: Some(TransformModalKind::RemoveBaseline),
        target_sheet_id: Some(SheetId::new("col-3")),
        ..Default::default()
    };
    let h = EguiUnitHarness::new(900.0, 700.0);
    let meta = h
        .run(|ui, tokens, m, intents| {
            let _ = render_transform_modal(ui.ctx(), &app, &mut ui_st, tokens, m, intents);
        })
        .meta;
    for wid in ["edit.transform.baseline_source.ols_linear_x", "edit.transform.baseline_source.paired_every_other"] {
        let e = meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing `{wid}`"));
        assert!(!e.enabled, "`{wid}` must be disabled on 3-column non-XY table");
        assert!(e.disabled_reason.is_some(), "`{wid}` must carry disabled_reason");
    }
}

#[test]
fn transform_values_modal_supports_log_m_units_zero_x_substitute_and_interchange_xy() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;

    use super::{TransformModalKind, build_standalone_transform_params};
    use crate::UiApp;
    use crate::dialogs_canvas::ActiveDialog;
    use crate::egui_shell::FrameInspectMeta;

    let mut doc = ProjectDocument::new("TransformValues Parity").unwrap();
    let mut xy1 = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    for (r, (x, y)) in [(0.0, 5.0), (1.0, 50.0), (10.0, 95.0)].into_iter().enumerate() {
        xy1.set_x_cell(r, Cell::number(x)).unwrap();
        xy1.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("xy-1", "Single Y", TableArchetype::Xy(xy1)).unwrap()).unwrap();
    let xy2 = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    doc.add_data_sheet(DataSheet::new("xy-2", "Two Y", TableArchetype::Xy(xy2)).unwrap()).unwrap();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
    doc.add_data_sheet(DataSheet::new("col-1", "Column", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    let xy1_ds = app.document().data_sheet(&SheetId::new("xy-1")).unwrap().clone();

    // 1. ConcentrationToLogM (uM) + zero_x_substitute + interchange_xy in standalone mode.
    let mut st = TransformModalsEguiState::default();
    st.values.standalone_x_preset = Some(String::from("log_m_um"));
    st.values.conc_unit_factor = 1e-6;
    st.values.zero_x_substitute_draft = String::from("1e-4");
    st.values.interchange_xy = true;
    let params = build_standalone_transform_params(&app, &xy1_ds, TransformModalKind::TransformValues, &st).expect("tv params");
    app.execute_command("transform.run", params).expect("run ConcentrationToLogM");
    let rs = app.document().result_sheets.last().expect("tv result");
    assert!(matches!(
        &rs.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor }),
            zero_x_substitute: Some(sub),
            interchange_xy: true,
            ..
        }) if (*molar_unit_factor - 1e-6).abs() < 1e-18 && (*sub - 1e-4).abs() < 1e-15
    ));
    let out_xy = match &rs.analyzable_data.as_ref().unwrap().archetype {
        TableArchetype::Xy(xy) => xy,
        other => panic!("expected XY output, got {other:?}"),
    };
    // Because X and Y were interchanged after X -> log10[M]:
    // Row 0: original X=0 -> sub 1e-4 uM -> log10(1e-10) = -10.0 now sits in Y; original Y=5.0 sits in X!
    assert!((out_xy.raw_x_value_at(0).unwrap() - 5.0).abs() < 1e-9);
    assert!((out_xy.data_sets[0].cells[0][0].active_number().unwrap() - (-10.0)).abs() < 1e-9);
    assert!((out_xy.data_sets[0].cells[1][0].active_number().unwrap() - (-6.0)).abs() < 1e-9);

    // 2. Edit-params hydration preserves conc_unit_factor, zero_x_substitute_draft, and interchange_xy.
    let (rs_id, rs_analysis) = (rs.id.clone(), rs.analysis.clone());
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: rs_id };
    app.canvas_dialogs.edit_params.draft = Some(rs_analysis);
    let mut edit_st = TransformModalsEguiState::default();
    sync_transform_edit_state(&app, &mut edit_st);
    assert!((edit_st.values.conc_unit_factor - 1e-6).abs() < 1e-18);
    assert!(edit_st.values.interchange_xy);
    assert!(!edit_st.values.zero_x_substitute_draft.is_empty());

    // 3. zero_x_substitute rejects 0 and negative values when X transform is logarithmic.
    for bad_sub in ["0", "-1e-6", "xyz"] {
        let mut bad_st = TransformModalsEguiState::default();
        bad_st.values.standalone_x_preset = Some(String::from("log_m_nm"));
        bad_st.values.zero_x_substitute_draft = String::from(bad_sub);
        assert!(build_standalone_transform_params(&app, &xy1_ds, TransformModalKind::TransformValues, &bad_st).is_err(), "bad_sub={bad_sub}");
    }

    // 4. UI renders unit dropdown & zero_x_substitute when ConcentrationToLogM active; interchange_xy disabled on multi-Y / Column.
    app.canvas_dialogs.active_dialog = ActiveDialog::None;
    let h = EguiUnitHarness::new(900.0, 760.0);
    let run_tv = |sheet_id: &str, x_slug: Option<&str>| {
        let mut s = TransformModalsEguiState {
            open_kind: Some(TransformModalKind::TransformValues),
            target_sheet_id: Some(SheetId::new(sheet_id)),
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::default();
        for pass in 0..2 {
            if pass == 1 {
                s.values.standalone_x_preset = x_slug.map(str::to_owned);
            }
            meta = h
                .run(|ui, tokens, m, intents| {
                    let _ = render_transform_modal(ui.ctx(), &app, &mut s, tokens, m, intents);
                })
                .meta;
        }
        meta
    };
    let m_xy1 = run_tv("xy-1", Some("log_m_um"));
    assert!(m_xy1.find_by_widget_id("edit.transform.x_conc_unit").is_some(), "expected molar unit dropdown");
    assert!(m_xy1.find_by_widget_id("edit.transform.zero_x_substitute").is_some(), "expected zero_x_substitute textbox");
    assert!(m_xy1.find_by_widget_id("edit.transform.interchange_xy").expect("interchange_xy").enabled);

    let m_xy1_none = run_tv("xy-1", None);
    assert!(m_xy1_none.find_by_widget_id("edit.transform.x_conc_unit").is_none());
    assert!(m_xy1_none.find_by_widget_id("edit.transform.zero_x_substitute").is_none());

    for disabled_sheet in ["xy-2", "col-1"] {
        let m = run_tv(disabled_sheet, Some("log10"));
        let cb = m.find_by_widget_id("edit.transform.interchange_xy").expect("interchange_xy");
        assert!(!cb.enabled, "interchange_xy must be disabled on {disabled_sheet}");
        assert!(cb.disabled_reason.is_some(), "interchange_xy disabled_reason required on {disabled_sheet}");
    }
}

#[test]
fn transform_modals_accesskit_inspect_and_screenshot_parity() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;

    use super::TransformModalKind;
    use super::state::BaselineSourceMode;
    use crate::UiApp;
    use crate::interaction::ViewportMetrics;

    let mut doc = ProjectDocument::new("Transform Visual Audit").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    xy.x_title = String::from("Conc (uM)");
    xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(0.0, 5.0), (0.1, 18.0), (1.0, 52.0), (10.0, 88.0), (100.0, 97.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("xy-1", "Dose Response", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 5).unwrap();
    for (c, title) in ["Blank", "Positive Ctrl", "Drug A", "Drug B"].into_iter().enumerate() {
        col.data_sets[c].title = String::from(title);
        for r in 0..5 {
            col.data_sets[c].cells[r][0] = Cell::number((c as f64 + 1.0) * 10.0 + r as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("col-1", "Assay Plate", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    let metrics = ViewportMetrics { logical_width: 1280.0, logical_height: 820.0, scale_factor: 1.0 };

    let verify_modal_inspect = |app: &mut UiApp, modal_name: &str, required_ids: &[&str]| {
        let snap = app.inspect_egui_shell_snapshot(metrics, Some("dialog"), true);
        let dlg = snap.dialog.as_ref().unwrap_or_else(|| panic!("expected open dialog snapshot for {modal_name}"));
        let all_nodes: Vec<&crate::inspect::UiWidgetNode> = dlg.tabs.iter().chain(&dlg.controls).chain(&dlg.buttons).collect();
        for &wid in required_ids {
            let n = all_nodes.iter().find(|n| n.widget_id == wid).unwrap_or_else(|| {
                let ids: Vec<&str> = all_nodes.iter().map(|n| n.widget_id.as_str()).collect();
                panic!("missing widget `{wid}` in {modal_name}; present: {ids:?}");
            });
            assert!(!n.label.trim().is_empty(), "widget `{wid}` in {modal_name} must have a non-empty AccessKit label");
            assert!(n.bounds.is_some(), "widget `{wid}` in {modal_name} must report bounds");
            if !n.enabled {
                assert!(n.disabled_reason.is_some(), "disabled widget `{wid}` in {modal_name} must have disabled_reason");
            }
        }
    };

    // 1. Normalize modal with Control column (0%) + Custom value (100%)
    app.egui_views.transform_modals.open_kind = Some(TransformModalKind::Normalize);
    app.egui_views.transform_modals.target_sheet_id = Some(SheetId::new("col-1"));
    let _ = app.inspect_egui_shell_snapshot(metrics, Some("dialog"), true);
    app.egui_views.transform_modals.normalize.zero_idx = Some(4);
    app.egui_views.transform_modals.normalize.zero_control_col = 0;
    app.egui_views.transform_modals.normalize.hundred_idx = Some(3);
    app.egui_views.transform_modals.normalize.hundred_custom_draft = String::from("100");
    verify_modal_inspect(
        &mut app,
        "Normalize",
        &[
            "edit.transform.norm_zero.3",
            "edit.transform.norm_zero.4",
            "edit.transform.norm_zero.control_col",
            "edit.transform.norm_hundred.3",
            "edit.transform.norm_hundred.4",
            "edit.transform.norm_hundred.custom_value",
        ],
    );

    // 2. Remove Baseline modal with all baseline source options, Add/Multiply, and retain checkbox
    app.egui_views.transform_modals.open_kind = Some(TransformModalKind::RemoveBaseline);
    app.egui_views.transform_modals.target_sheet_id = Some(SheetId::new("col-1"));
    let _ = app.inspect_egui_shell_snapshot(metrics, Some("dialog"), true);
    app.egui_views.transform_modals.baseline.source_mode = BaselineSourceMode::ColumnsRowWise;
    app.egui_views.transform_modals.baseline.cols = vec![0];
    app.egui_views.transform_modals.baseline.retain_unselected_columns = true;
    verify_modal_inspect(
        &mut app,
        "Remove Baseline",
        &[
            "edit.transform.baseline_source.columns_row_wise",
            "edit.transform.baseline_source.columns_mean",
            "edit.transform.baseline_source.row_range_mean",
            "edit.transform.baseline_source.constant",
            "edit.transform.baseline_source.first_last_linear",
            "edit.transform.baseline_source.ols_linear_x",
            "edit.transform.baseline_source.paired_every_other",
            "edit.transform.baseline_col.0",
            "edit.transform.baseline_operation.add",
            "edit.transform.baseline_operation.multiply",
            "edit.transform.baseline.retain_unselected",
        ],
    );

    // 3. Transform Values modal with log10[M], unit dropdown, zero-X substitute, and Interchange X/Y
    app.egui_views.transform_modals.open_kind = Some(TransformModalKind::TransformValues);
    app.egui_views.transform_modals.target_sheet_id = Some(SheetId::new("xy-1"));
    let _ = app.inspect_egui_shell_snapshot(metrics, Some("dialog"), true);
    app.egui_views.transform_modals.values.standalone_x_preset = Some(String::from("log_m_um"));
    app.egui_views.transform_modals.values.conc_unit_factor = 1e-6;
    app.egui_views.transform_modals.values.zero_x_substitute_draft = String::from("1e-4");
    app.egui_views.transform_modals.values.interchange_xy = true;
    verify_modal_inspect(
        &mut app,
        "Transform Values",
        &[
            "edit.transform.x_transform",
            "edit.transform.y_transform",
            "edit.transform.x_conc_unit",
            "edit.transform.zero_x_substitute",
            "edit.transform.interchange_xy",
        ],
    );
}

fn math_spec(
    x_transform: Option<MathTransformPreset>,
    y_transform: Option<MathTransformPreset>,
    pharmacology_preset: Option<PharmacologyTransformPreset>,
    zero_x_substitute: Option<f64>,
) -> AnalysisSpec {
    AnalysisSpec::new(
        "an-math",
        "xy-1",
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform,
            y_transform,
            error_propagation: ErrorPropagationMode::default(),
            pharmacology_preset,
            interchange_xy: false,
            zero_x_substitute,
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::default(),
        }),
    )
    .expect("valid math spec")
}

#[test]
fn confirming_a_saved_math_transform_without_an_edit_keeps_every_setting() {
    use curvebook_doc::{Cell, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;

    use super::TransformModalKind;
    use crate::UiApp;
    use crate::dialogs_canvas::ActiveDialog;
    use crate::i18n::LocalePreset;

    let linear = |slope: f64, intercept: f64| Some(MathTransformPreset::LinearScale { slope, intercept });
    let reciprocal = Some(MathTransformPreset::Reciprocal);
    let specs = [
        math_spec(reciprocal, None, None, Some(0.001)),
        math_spec(None, None, Some(PharmacologyTransformPreset::LineweaverBurk), Some(0.001)),
        math_spec(None, Some(MathTransformPreset::Log10), None, Some(0.001)),
        math_spec(Some(MathTransformPreset::Exp10), None, None, Some(-3.0)),
        math_spec(Some(MathTransformPreset::Log10), None, None, Some(1.25e-7)),
        math_spec(None, linear(1.0, 5e-13), None, None),
        math_spec(None, linear(1.0 + 1e-13, 0.0), None, None),
        math_spec(None, linear(1.0 / 49.0, 0.0), None, None),
        math_spec(None, linear(5e-324, 0.0), None, None),
    ];
    for locale in [LocalePreset::period_comma("en"), LocalePreset::comma_semicolon("de")] {
        for spec in &specs {
            let mut doc = ProjectDocument::new("Round trip").unwrap();
            let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
            for (r, x) in [0.0, 1.0].into_iter().enumerate() {
                xy.set_x_cell(r, Cell::number(x)).unwrap();
                xy.data_sets[0].cells[r][0] = Cell::number(2.0);
            }
            doc.add_data_sheet(DataSheet::new("xy-1", "Doses", TableArchetype::Xy(xy)).unwrap()).unwrap();
            let mut app = UiApp::from_session(Session::from_document(doc));
            app.locale_preset = locale.clone();
            app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("rs-1") };
            app.canvas_dialogs.edit_params.draft = Some(spec.clone());
            let ds = app.document().data_sheets[0].clone();
            let mut state = TransformModalsEguiState::default();
            sync_transform_edit_state(&app, &mut state);
            let mut intents = PendingUiIntents::default();
            let confirmed = commit_edit_transform_draft_if_needed(&app, Some(&ds), TransformModalKind::TransformValues, &mut state, &mut intents);
            assert!(confirmed, "{:?}: {:?}", spec.kind, state.validation_error);
            for intent in intents.intents() {
                if let UiIntent::SetEditParamsDraft { spec: stored } = intent {
                    assert_eq!(stored.kind, spec.kind);
                }
            }
        }
    }
}

#[test]
fn zero_x_substitute_names_its_unit_and_previews_the_transformed_value() {
    use super::transform_values::{zero_x_label_and_placeholder, zero_x_preview};
    use crate::i18n::LocalePreset;

    let locale = LocalePreset::period_comma("en");
    for (factor, label, example) in [
        (1.0, "Substitute for X = 0 (M):", "Optional, e.g. 1e-12"),
        (1e-3, "Substitute for X = 0 (mM):", "Optional, e.g. 1e-9"),
        (1e-6, "Substitute for X = 0 (\u{b5}M):", "Optional, e.g. 1e-6"),
        (1e-9, "Substitute for X = 0 (nM):", "Optional, e.g. 1e-3"),
        (1e-12, "Substitute for X = 0 (pM):", "Optional, e.g. 1"),
    ] {
        let preset = Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: factor });
        assert_eq!(zero_x_label_and_placeholder(preset), (label.to_owned(), example.to_owned()));
        let substitute: f64 = example.trim_start_matches("Optional, e.g. ").parse().unwrap();
        let preview = zero_x_preview(substitute, preset, &locale);
        assert!(preview.ends_with("\u{2192} -12"), "{preview}");
    }
    let log10 = Some(MathTransformPreset::Log10);
    assert_eq!(zero_x_label_and_placeholder(log10), (String::from("Substitute for X = 0:"), String::from("Optional")));
    assert_eq!(zero_x_preview(0.001, log10, &locale), "X=0 \u{2192} 0.001 \u{2192} -3");
}

#[test]
fn row_sample_dialog_leaves_the_seed_empty_when_the_random_source_fails() {
    use super::TransformModalKind;

    let mut state = TransformModalsEguiState::default();
    crate::fresh_seed::tests::RANDOM_SOURCE_FAILS.set(true);
    super::sync_standalone_transform_state(TransformModalKind::RandomSample, &mut state);
    assert_eq!(state.random_sample.seed_draft, "", "the user must type a seed; none may be made up");
    let err = super::random_sample::validate_and_build_random_sample_spec(None, &state, None).unwrap_err();
    assert!(err.contains("RNG seed must be a whole number"), "{err}");
}

#[test]
fn untouched_tab_visit_and_commit_preserve_pharmacology_baseline_and_extract_specs() {
    use super::TransformModalKind;
    use crate::UiApp;
    use crate::dialogs_canvas::ActiveDialog;
    use crate::egui_shell::{FrameInspectMeta, Tokens};
    use curvebook_doc::{
        BaselineKind, BaselineOperation, Cell, DataSheet, ExtractColumnRef, ExtractRoleBindings, MultipleVariablesTable, ProjectDocument, SheetId,
        SubcolumnMode, TableArchetype, TableKind, VariableRole, XyTable,
    };
    use curvebook_engine::Session;

    let mut doc = ProjectDocument::new("Untouched Transform Unit").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    for (r, x) in [1.0, 2.0, 4.0].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(x * 10.0);
        xy.data_sets[1].cells[r][0] = Cell::number(x * 20.0);
    }
    doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut mv = MultipleVariablesTable::new(2, 3).unwrap();
    mv.variables[0].title = String::from("Dose");
    mv.variables[0].role = VariableRole::Continuous;
    mv.variables[1].title = String::from("Resp");
    mv.variables[1].role = VariableRole::Continuous;
    for r in 0..3 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
        mv.variables[1].cells[r] = Cell::number(((r + 1) * 5) as f64);
    }
    doc.add_data_sheet(DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let xy_ds = app.document().data_sheet(&SheetId::new("xy-1")).unwrap().clone();
    let mv_ds = app.document().data_sheet(&SheetId::new("mv-1")).unwrap().clone();

    // F1: clicking Standard Functions tab preserves saved LineweaverBurk; explicit `pharmacology.none` clears it.
    let pharm_spec = math_spec(None, None, Some(PharmacologyTransformPreset::LineweaverBurk), Some(1e-6));
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-lb") };
    app.canvas_dialogs.edit_params.draft = Some(pharm_spec);
    let mut st = TransformModalsEguiState::default();
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let render_once = |app: &UiApp, state: &mut TransformModalsEguiState, events: Vec<egui::Event>| {
        let raw =
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 680.0))), events, ..Default::default() };
        let (mut meta, mut intents) = (FrameInspectMeta::default(), PendingUiIntents::default());
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_transform_modal(ui.ctx(), app, state, &tokens, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
        (meta, intents)
    };
    let click = |app: &UiApp, state: &mut TransformModalsEguiState, wid: &str| {
        let _ = render_once(app, state, Vec::new());
        let pos = render_once(app, state, Vec::new()).0.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing `{wid}`")).clipped_rect.center();
        let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let _ = render_once(app, state, vec![egui::Event::PointerMoved(pos), btn(true)]);
        render_once(app, state, vec![btn(false)]).1
    };
    let tab_intents = click(&app, &mut st, "edit.transform.mode.standard");
    assert!(!st.values.pharmacology_mode);
    assert!(tab_intents.intents().is_empty(), "switching to Standard Functions tab must not mutate draft: {:?}", tab_intents.intents());
    let mut commit_intents = PendingUiIntents::default();
    assert!(commit_edit_transform_draft_if_needed(&app, Some(&xy_ds), TransformModalKind::TransformValues, &mut st, &mut commit_intents));
    assert!(commit_intents.intents().is_empty(), "untouched OK must not emit draft patch");
    let _ = click(&app, &mut st, "edit.transform.mode.pharmacology");
    let _ = click(&app, &mut st, "edit.transform.pharmacology");
    let clear_intents = click(&app, &mut st, "edit.transform.pharmacology.none");
    assert!(clear_intents.intents().iter().any(|i| matches!(
        i,
        UiIntent::SetEditParamsDraft { spec }
            if matches!(&spec.kind, AnalysisKind::Transform(TransformAnalysisSpec::Math { pharmacology_preset: None, .. }))
    )));

    // F2 & F3: untouched RemoveBaseline (`Some(ColumnsRowWise)`) & ExtractAndRearrange emit zero rewrites.
    let rb_spec = AnalysisSpec::new(
        "res-rb",
        "xy-1",
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0, 1],
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::ColumnsRowWise(vec![0, 1])),
            retain_unselected_columns: false,
        }),
    )
    .unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-rb") };
    app.canvas_dialogs.edit_params.draft = Some(rb_spec);
    sync_transform_edit_state(&app, &mut st);
    let mut rb_intents = PendingUiIntents::default();
    assert!(commit_edit_transform_draft_if_needed(&app, Some(&xy_ds), TransformModalKind::RemoveBaseline, &mut st, &mut rb_intents));
    assert!(rb_intents.intents().is_empty(), "untouched RemoveBaseline must not rewrite baseline_kind");

    let ext_spec = AnalysisSpec::new(
        "res-ext",
        "mv-1",
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: TableKind::Xy,
            derived_columns: Vec::new(),
            complete_rows_only: false,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: Some(ExtractRoleBindings {
                x: Some(ExtractColumnRef::Name(String::from("Dose"))),
                response: Some(ExtractColumnRef::Name(String::from("Resp"))),
                ..Default::default()
            }),
        }),
    )
    .unwrap();
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-ext") };
    app.canvas_dialogs.edit_params.draft = Some(ext_spec);
    sync_transform_edit_state(&app, &mut st);
    let mut ext_intents = PendingUiIntents::default();
    assert!(commit_edit_transform_draft_if_needed(&app, Some(&mv_ds), TransformModalKind::ExtractAndRearrange, &mut st, &mut ext_intents));
    assert!(ext_intents.intents().is_empty(), "untouched ExtractAndRearrange must not rewrite selected_data_sets");
}

#[test]
fn simulate_seed_validation_preserves_legacy_and_omits_monte_carlo() {
    use super::TransformModalKind;
    use super::simulate::validate_and_build_simulate_spec;
    let en = crate::i18n::LocalePreset::for_locale("en");
    let mut st = TransformModalsEguiState::default();
    st.simulate.seed_draft = String::from("0");
    assert!(validate_and_build_simulate_spec(&st, &en, None).is_err(), "new simulation must reject seed 0");
    assert!(validate_and_build_simulate_spec(&st, &en, Some(0)).is_ok(), "legacy saved seed 0 must remain valid");
    let over = curvebook_platform::MAX_JS_SAFE_SEED + 1;
    st.simulate.seed_draft = over.to_string();
    assert!(validate_and_build_simulate_spec(&st, &en, None).is_err(), "new simulation must reject > MAX_JS_SAFE_SEED");
    assert!(validate_and_build_simulate_spec(&st, &en, Some(over)).is_ok(), "legacy > MAX_JS_SAFE_SEED must remain valid");
    let h = EguiUnitHarness::new(720.0, 620.0);
    let app = crate::UiApp::from_session(curvebook_engine::Session::new());
    let mut open_st = TransformModalsEguiState { open_kind: Some(TransformModalKind::Simulate), ..Default::default() };
    let out = h.run(|ui, tokens, meta, intents| {
        super::render_transform_modal(ui.ctx(), &app, &mut open_st, tokens, meta, intents);
    });
    let seed_node = out.meta.find_by_widget_id("edit.transform.simulate.seed").expect("seed node");
    assert_eq!(seed_node.label, "RNG Seed");
    assert!(seed_node.enabled);
    assert!(out.texts().iter().all(|t| !t.to_ascii_lowercase().contains("monte carlo")));
}
