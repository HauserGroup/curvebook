use super::super::test_harness::EguiUnitHarness;
use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ProjectDocument, SheetId};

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
