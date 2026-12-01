//! Desktop-picker vs headless `graph.setKind` preset parity, single-undo atomicity, and rejection tests (`R16.20`).
#![forbid(unsafe_code)]

use curvebook_doc::{DiagnosticPlotKind, ErrorBarMetric, ErrorCode, GraphKind, GroupedArrangement, HistogramDisplayStyle, SheetId, SummaryMeasure};
use curvebook_engine::Session;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::control_io::host_routing::commit_active_modal_dialog;
use serde_json::json;

use crate::common::TestRes;
use crate::helpers::{exec, gui};

fn assert_r16_20_rejection_atomicity(app: &mut UiApp, headless: &mut Session) -> TestRes {
    let xy_id = SheetId::from("g-xy");
    let grp_id = SheetId::from("g-grp");
    let ui_xy_before = app.document().graph_sheet(&xy_id).ok_or("missing g-xy")?.spec.clone();
    let ui_grp_before = app.document().graph_sheet(&grp_id).ok_or("missing g-grp")?.spec.clone();
    let ui_undo_before = app.session().undo_depth();
    let hl_undo_before = headless.undo_depth();

    for bad_params in [
        json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "parts.waffle" }),
        json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "grouped_arrangement": "stacked" }),
        json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "error_bar_metric": "sd" }),
        json!({ "sheet_id": "g-xy", "kind": "diagnostic", "option_id": "diag.volcano", "histogram_display_style": "bars" }),
    ] {
        let ui_err = app.execute_command("graph.setKind", bad_params.clone()).err().ok_or("expected desktop rejection")?;
        let hl_err = headless.execute("graph.setKind", bad_params).err().ok_or("expected headless rejection")?;
        assert_eq!(ui_err.code, ErrorCode::BadInput);
        assert_eq!(hl_err.code, ErrorCode::BadInput);
    }

    assert_eq!(app.document().graph_sheet(&xy_id).ok_or("missing g-xy")?.spec, ui_xy_before);
    assert_eq!(app.document().graph_sheet(&grp_id).ok_or("missing g-grp")?.spec, ui_grp_before);
    assert_eq!(headless.document().graph_sheet(&xy_id).ok_or("missing g-xy")?.spec, ui_xy_before);
    assert_eq!(headless.document().graph_sheet(&grp_id).ok_or("missing g-grp")?.spec, ui_grp_before);
    assert_eq!(app.session().undo_depth(), ui_undo_before);
    assert_eq!(headless.undo_depth(), hl_undo_before);
    Ok(())
}

#[test]
fn r16_20_desktop_picker_and_headless_set_kind_parity_undo_and_rejection() -> TestRes {
    fn seed_pair() -> Result<(UiApp, Session), String> {
        let mut sess = Session::new();
        for (cmd, params) in [
            ("sheet.createData", json!({ "sheet_id": "ds-xy", "title": "XY", "archetype": "xy", "cols": 2, "rows": 4, "replicates": 2 })),
            ("sheet.createData", json!({ "sheet_id": "ds-grp", "title": "Grouped", "archetype": "grouped", "cols": 2, "rows": 3, "replicates": 3 })),
            ("sheet.createData", json!({ "sheet_id": "ds-col", "title": "Column", "archetype": "column", "cols": 2, "rows": 5 })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "ds-xy", "kind": "xy" })),
            ("graph.create", json!({ "sheet_id": "g-grp", "data_sheet_id": "ds-grp", "kind": "grouped" })),
            ("graph.create", json!({ "sheet_id": "g-hist", "data_sheet_id": "ds-col", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-diag", "data_sheet_id": "ds-grp", "kind": "grouped" })),
        ] {
            sess.execute(cmd, params).map_err(|e| e.to_string())?;
        }
        let app = UiApp::from_session(Session::from_document(sess.document().clone()));
        let headless = Session::from_document(sess.document().clone());
        Ok((app, headless))
    }

    let (mut app, mut headless) = seed_pair()?;

    // Verify exact desktop-picker vs headless `graph.setKind` parity + single undo step across
    // XY, Grouped, Histogram, and Diagnostic graphs.
    let cases = [
        (
            "g-xy",
            "xy.scatter_line",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sem,
            json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter_line", "error_bar_metric": "sem" }),
            GraphKind::Xy,
        ),
        (
            "g-xy",
            "xy.scatter",
            SummaryMeasure::Mean,
            ErrorBarMetric::ConfidenceInterval95,
            json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "ci95" }),
            GraphKind::Xy,
        ),
        (
            "g-grp",
            "grouped.interleaved",
            SummaryMeasure::Median,
            ErrorBarMetric::ConfidenceInterval95,
            json!({
                "sheet_id": "g-grp",
                "kind": "grouped",
                "option_id": "grouped.interleaved",
                "summary_measure": "median",
                "error_bar_metric": "ci95"
            }),
            GraphKind::Grouped,
        ),
        (
            "g-grp",
            "grouped.stacked",
            SummaryMeasure::GeometricMean,
            ErrorBarMetric::ConfidenceInterval95,
            json!({
                "sheet_id": "g-grp",
                "kind": "grouped",
                "option_id": "grouped.stacked",
                "summary_measure": "geometric_mean"
            }),
            GraphKind::Grouped,
        ),
        (
            "g-grp",
            "grouped.superimposed",
            SummaryMeasure::Mean,
            ErrorBarMetric::Range,
            json!({
                "sheet_id": "g-grp",
                "kind": "grouped",
                "option_id": "grouped.superimposed",
                "summary_measure": "mean",
                "error_bar_metric": "range"
            }),
            GraphKind::Grouped,
        ),
        (
            "g-hist",
            "hist.bars",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sd,
            json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars" }),
            GraphKind::Histogram,
        ),
        (
            "g-hist",
            "hist.cumulative",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sd,
            json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" }),
            GraphKind::Histogram,
        ),
        (
            "g-diag",
            "diag.forest",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sd,
            json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest" }),
            GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot),
        ),
        (
            "g-xy",
            "diag.volcano",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sd,
            json!({ "sheet_id": "g-xy", "kind": "diagnostic", "option_id": "diag.volcano" }),
            GraphKind::Diagnostic(DiagnosticPlotKind::Volcano),
        ),
    ];

    for (gid_str, option_id, summary, eb, headless_params, expected_kind) in cases {
        let gid = SheetId::try_new(gid_str).map_err(|e| e.to_string())?;
        let spec_before = app.document().graph_sheet(&gid).ok_or("missing desktop graph")?.spec.clone();
        assert_eq!(headless.document().graph_sheet(&gid).ok_or("missing headless graph")?.spec, spec_before);
        let ui_undo_before = app.session().undo_depth();
        let hl_undo_before = headless.undo_depth();

        // Open desktop Change Graph Type modal, configure preset, verify single intent, and commit via host route.
        let _ = gui(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.changeGraphType.open", "params": { "sheet_id": gid_str } }))?;
        app.canvas_dialogs.change_graph_type.selected_option_id = option_id.to_owned();
        app.canvas_dialogs.change_graph_type.summary_measure = summary;
        app.canvas_dialogs.change_graph_type.error_bar_metric = eb;

        let intents = app.canvas_dialogs.change_graph_type.commit_intents(app.document());
        assert_eq!(intents.len(), 1, "desktop picker for `{option_id}` must emit one atomic intent");
        assert_eq!(intents[0].command_id, "graph.setKind");

        let mut preview_spec = spec_before.clone();
        assert!(app.canvas_dialogs.change_graph_type.apply_to_spec(&mut preview_spec));

        let commit_out = commit_active_modal_dialog(&mut app, |_, _| Err(String::from("unexpected palette callback")))?;
        assert_eq!(commit_out.command_id.as_deref(), Some("graph.setKind"));

        // Execute headless `graph.setKind` with equivalent preset parameters.
        headless.execute("graph.setKind", headless_params).map_err(|e| e.to_string())?;

        let ui_graph = app.document().graph_sheet(&gid).ok_or("missing desktop graph after commit")?.clone();
        let hl_graph = headless.document().graph_sheet(&gid).ok_or("missing headless graph after commit")?.clone();
        assert_eq!(ui_graph.spec.kind, expected_kind, "unexpected kind for `{option_id}`");
        assert_eq!(ui_graph.spec, hl_graph.spec, "desktop vs headless GraphSpec mismatch for `{option_id}`");
        assert_eq!(ui_graph.spec, preview_spec, "desktop preview vs committed GraphSpec mismatch for `{option_id}`");
        assert!(ui_graph.initialized && hl_graph.initialized);

        if option_id == "hist.cumulative" {
            assert_eq!(ui_graph.spec.histogram.display_style, HistogramDisplayStyle::XyCurve);
            assert!(ui_graph.spec.histogram.cumulative);
        } else if option_id == "grouped.stacked" {
            assert_eq!(ui_graph.spec.grouped_arrangement, GroupedArrangement::Stacked);
            assert!(ui_graph.spec.series.iter().all(|s| s.y_error_bars.is_none()));
        }

        // One undo step on success restores exact prior GraphSpec on both desktop and headless.
        assert_eq!(app.session().undo_depth(), ui_undo_before + 1, "expected 1 desktop undo step for `{option_id}`");
        assert_eq!(headless.undo_depth(), hl_undo_before + 1, "expected 1 headless undo step for `{option_id}`");
        exec(&mut app, "edit.undo", json!({}))?;
        headless.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
        assert_eq!(app.document().graph_sheet(&gid).ok_or("missing desktop graph after undo")?.spec, spec_before);
        assert_eq!(headless.document().graph_sheet(&gid).ok_or("missing headless graph after undo")?.spec, spec_before);

        // Redo to keep states aligned for subsequent transitions.
        exec(&mut app, "edit.redo", json!({}))?;
        headless.execute("edit.redo", json!({})).map_err(|e| e.to_string())?;
        assert_eq!(app.document().graph_sheet(&gid).ok_or("missing desktop graph after redo")?.spec, ui_graph.spec);
        assert_eq!(headless.document().graph_sheet(&gid).ok_or("missing headless graph after redo")?.spec, hl_graph.spec);
    }

    // Verify rejection atomicity: invalid option_id or incompatible options leave graph & undo stack untouched.
    assert_r16_20_rejection_atomicity(&mut app, &mut headless)
}
