use super::super::test_harness::EguiUnitHarness;
use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ProjectDocument, SheetId, TableArchetype};

#[test]
fn roc_direction_and_scope_controls_render_with_accesskit_and_emit_intents() {
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, ResultSheet, RocSpec};

    let mut doc = ProjectDocument::new("roc-ui").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, 3).unwrap();
    for (c, (title, vals)) in [("Ctrl", [1.0, 2.0, 3.0]), ("Case", [4.0, 5.0, 6.0])].into_iter().enumerate() {
        col.data_sets[c].title = String::from(title);
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    doc.add_data_sheet(DataSheet::new("col-1", "Scores", TableArchetype::Column(col)).unwrap()).unwrap();
    let spec = AnalysisSpec::new("res-roc", "col-1", AnalysisKind::RocCurve(RocSpec::default())).unwrap();
    doc.add_result_sheet(ResultSheet::new(spec.clone()).unwrap()).unwrap();
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-roc") };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(spec), ..Default::default() };
    let h = EguiUnitHarness::new(1024.0, 900.0);
    h.ctx.enable_accesskit();
    let mut state = StatsModalsEguiState::default();
    let frame = |evs: Vec<egui::Event>, st: &mut StatsModalsEguiState| {
        let mut raw = h.raw_input();
        raw.events = evs;
        h.run_with_input(raw, |ui, tokens, meta, intents| {
            let _ = render_stat_params_modal(ui.ctx(), &app, st, tokens, meta, intents);
        })
    };
    let _ = frame(Vec::new(), &mut state);
    let r = frame(Vec::new(), &mut state);
    assert!(r.intents.is_empty(), "idle render must emit zero intents");
    for wid in ["edit.roc.direction.higher", "edit.roc.direction.lower", "edit.roc.scope.external", "edit.roc.scope.apparent"] {
        let entry = r.meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing {wid}"));
        let node = r.accesskit_update.as_ref().and_then(|u| u.nodes.iter().find(|(nid, _)| *nid == entry.accesskit_id).map(|(_, n)| n));
        assert!(node.is_some_and(|n| n.role() == egui::accesskit::Role::RadioButton), "{wid} must expose RadioButton: {node:?}");
    }
    let pos = r.meta.find_by_widget_id("edit.roc.direction.lower").unwrap().clipped_rect.center();
    let btn = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let _ = frame(vec![egui::Event::PointerMoved(pos), btn(true)], &mut state);
    let r_click = frame(vec![btn(false)], &mut state);
    assert!(!r_click.intents.is_empty(), "clicking lower direction must emit draft edit intent");
}
