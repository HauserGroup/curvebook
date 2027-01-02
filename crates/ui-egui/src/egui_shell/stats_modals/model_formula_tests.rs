use super::*;
use crate::egui_shell::UiIntent;
use curvebook_doc::{
    AnalysisSpec, DataSheet, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, ProjectDocument, TableArchetype, VariableRole,
};

#[test]
fn mv_km_cohort_column_change_resets_multiplicity_level_numbers() {
    let mut doc = ProjectDocument::new("KmCohort").expect("doc");
    let mut mv = MultipleVariablesTable::new(4, 3).expect("mv");
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("ArmA");
    mv.variables[2].role = VariableRole::Categorical;
    mv.variables[3].title = String::from("ArmB");
    mv.variables[3].role = VariableRole::Categorical;
    doc.add_data_sheet(DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");

    let mut spec = AnalysisSpec::new(
        "res-km",
        "mv-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 1 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: Some(1),
                selected_pairs: Some(vec![(0, 1)]),
            },
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: Some(2),
            treat_other_as: Default::default(),
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: Some(curvebook_doc::StableGroupRef::Level { label: String::from("Drug") }),
            display_metric: None,
        }),
    )
    .expect("km spec");
    spec.level_numbering = vec![curvebook_doc::LevelNumbering::single(2, vec![String::from("Ctrl"), String::from("Drug")])];

    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let raw = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
    let mut meta = FrameInspectMeta::default();
    let mut out = ctx.run_ui(raw(), |ui| {
        render_stat_mv_data_tab(ui, &doc, &spec, &tokens, &mut meta, &mut PendingUiIntents::default());
    });
    out.textures_delta.clear();

    let click_widget = |wid: &str| {
        let pos = meta.find_by_widget_id(wid).expect(wid).clipped_rect.center();
        let mut click_intents = PendingUiIntents::default();
        for pressed in [true, false] {
            let mut input = raw();
            input.events.push(egui::Event::PointerMoved(pos));
            input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            let mut out_c = ctx.run_ui(input, |ui| {
                render_stat_mv_data_tab(ui, &doc, &spec, &tokens, &mut FrameInspectMeta::default(), &mut click_intents);
            });
            out_c.textures_delta.clear();
        }
        click_intents
            .intents()
            .iter()
            .find_map(|i| match i {
                UiIntent::SetEditParamsDraft { spec } => Some(spec.as_ref().clone()),
                _ => None,
            })
            .expect("SetEditParamsDraft on cohort click")
    };

    let updated = click_widget("edit.km.group.3");
    let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, mv_group_column, reference_group, .. }) = &updated.kind else {
        panic!("expected KM");
    };
    assert_eq!(*reference_group, None, "CB-2133: the reference was a level of the previous cohort column");
    assert_eq!(*mv_group_column, Some(3));
    assert_eq!(multiplicity.effective_control_column(), Some(0), "changing KM cohort column must reset control_column back to level 0");
    assert_eq!(multiplicity.selected_pairs, None, "changing KM cohort column must clear selected_pairs");
    assert!(updated.level_numbering.is_empty(), "changing KM cohort column must clear stale level_numbering");

    let cleared = click_widget("edit.km.group.2");
    let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, .. }) = &cleared.kind else {
        panic!("expected KM");
    };
    assert_eq!(*mv_group_column, None);
    assert!(cleared.level_numbering.is_empty(), "removing KM cohort column must clear stale level_numbering");
}

#[test]
fn km_reference_group_syncs_with_dunnett_control_column() {
    let mut doc = ProjectDocument::new("KmRefSync").expect("doc");
    let mut surv = curvebook_doc::SurvivalTable::new(3, 3).expect("surv");
    surv.cohorts[0].title = String::from("ArmA");
    surv.cohorts[1].title = String::from("ArmB");
    surv.cohorts[2].title = String::from("ArmC");
    doc.add_data_sheet(DataSheet::new("surv-1", "Surv", TableArchetype::Survival(surv)).expect("ds")).expect("add");
    let spec = AnalysisSpec::new(
        "res-km-sync",
        "surv-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 2 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: Some(2),
                selected_pairs: None,
            },
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: Some(curvebook_doc::StableGroupRef::Column { index: 2 }),
            display_metric: None,
        }),
    )
    .expect("spec");

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tokens = Tokens::default();
    let raw = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
    let mut meta = FrameInspectMeta::default();
    let mut out = ctx.run_ui(raw(), |ui| {
        let mut form = FormCtx::modal(ui, &tokens, &mut meta);
        render_km_reference_cohort_picker(
            &mut form,
            &doc,
            &spec,
            Some(&curvebook_doc::StableGroupRef::Column { index: 2 }),
            &mut PendingUiIntents::default(),
        );
    });
    out.textures_delta.clear();
    let dd_pos = meta.find_by_widget_id("edit.km.reference_group").expect("reference dropdown").clipped_rect.center();
    for pressed in [true, false] {
        let mut input = raw();
        input.events.push(egui::Event::PointerMoved(dd_pos));
        input.events.push(egui::Event::PointerButton {
            pos: dd_pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out_o = ctx.run_ui(input, |ui| {
            let mut m = FrameInspectMeta::default();
            let mut form = FormCtx::modal(ui, &tokens, &mut m);
            render_km_reference_cohort_picker(
                &mut form,
                &doc,
                &spec,
                Some(&curvebook_doc::StableGroupRef::Column { index: 2 }),
                &mut PendingUiIntents::default(),
            );
        });
        out_o.textures_delta.clear();
    }
    let mut out_p = ctx.run_ui(raw(), |ui| {
        let mut m = FrameInspectMeta::default();
        let mut form = FormCtx::modal(ui, &tokens, &mut m);
        render_km_reference_cohort_picker(
            &mut form,
            &doc,
            &spec,
            Some(&curvebook_doc::StableGroupRef::Column { index: 2 }),
            &mut PendingUiIntents::default(),
        );
    });
    out_p.textures_delta.clear();
    let arm_a_bounds = out_p
        .platform_output
        .accesskit_update
        .as_ref()
        .and_then(|u| u.nodes.iter().find_map(|(_, n)| (n.label() == Some("ArmA")).then(|| n.bounds()).flatten()))
        .expect("ArmA popup option bounds");
    let arm_a_pos = egui::pos2(((arm_a_bounds.x0 + arm_a_bounds.x1) * 0.5) as f32, ((arm_a_bounds.y0 + arm_a_bounds.y1) * 0.5) as f32);
    let mut click_intents = PendingUiIntents::default();
    for pressed in [true, false] {
        let mut input = raw();
        input.events.push(egui::Event::PointerMoved(arm_a_pos));
        input.events.push(egui::Event::PointerButton {
            pos: arm_a_pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out_c = ctx.run_ui(input, |ui| {
            let mut m = FrameInspectMeta::default();
            let mut form = FormCtx::modal(ui, &tokens, &mut m);
            render_km_reference_cohort_picker(&mut form, &doc, &spec, Some(&curvebook_doc::StableGroupRef::Column { index: 2 }), &mut click_intents);
        });
        out_c.textures_delta.clear();
    }
    let updated = click_intents
        .intents()
        .iter()
        .find_map(|i| match i {
            UiIntent::SetEditParamsDraft { spec } => Some(spec.as_ref().clone()),
            _ => None,
        })
        .expect("SetEditParamsDraft when selecting ArmA reference cohort");
    let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { reference_group, multiplicity, .. }) = updated.kind else {
        panic!("expected KM");
    };
    assert_eq!(reference_group, Some(curvebook_doc::StableGroupRef::Column { index: 0 }));
    assert_eq!(multiplicity.method, MultiplicityMethod::Dunnett { control_column: 0 });
    assert_eq!(multiplicity.control_column, None);
}
