//! Unit tests for `dialog_actions` (`W6` multivariate controls, widget click table, and transform sync).

use super::*;
use crate::inspect::{UiTreeSnapshot, UiWidgetNode, inspect_ui_tree_for_metrics};
use crate::interaction::{UiInputEvent, ViewportMetrics, dispatch_ui_event};

fn inspect_dialog(app: &UiApp) -> UiTreeSnapshot {
    inspect_ui_tree_for_metrics(app, ViewportMetrics::new(1280.0, 800.0, 1.0), Some("dialog"), false)
}

fn dialog_node<'a>(snap: &'a UiTreeSnapshot, wid: &str) -> Option<&'a UiWidgetNode> {
    snap.dialog.as_ref().and_then(|d| d.tabs.iter().chain(d.controls.iter()).chain(d.buttons.iter()).find(|n| n.widget_id == wid))
}

fn make_9col_mv_app() -> Result<(UiApp, SheetId, SheetId), String> {
    let mut app = UiApp::new();
    let created = app
        .execute_command("sheet.createData", json!({ "sheet_id": "mv-9", "kind": "multiple_variables", "cols": 9, "rows": 8, "auto_family": false }))
        .map_err(|e| e.to_string())?;
    let ds_id = SheetId::from(created.payload["sheet_id"].as_str().ok_or("missing mv sheet_id")?);
    app.execute_command("table.setVariableRole", json!({ "sheet_id": ds_id.as_str(), "col": 0, "role": "label" })).map_err(|e| e.to_string())?;
    app.execute_command("table.setVariableRole", json!({ "sheet_id": ds_id.as_str(), "col": 1, "role": "categorical" }))
        .map_err(|e| e.to_string())?;
    let mut edits = Vec::new();
    for r in 0..8usize {
        let grp = if r < 4 { "Ctrl" } else { "Treat" };
        edits.push(json!({ "row": r, "col": 0, "value": format!("S{r}") }));
        edits.push(json!({ "row": r, "col": 1, "value": grp }));
        for c in 2..9usize {
            edits.push(json!({ "row": r, "col": c, "value": ((r + 1) * (c + 1)) as f64 + if r >= 4 { 10.0 } else { 0.0 } }));
        }
    }
    app.execute_command("table.setCells", json!({ "sheet_id": ds_id.as_str(), "edits": edits })).map_err(|e| e.to_string())?;
    let g =
        app.execute_command("graph.create", json!({ "data_sheet_id": ds_id.as_str(), "kind": "multiple_variables" })).map_err(|e| e.to_string())?;
    let gs_id = SheetId::from(g.payload["sheet_id"].as_str().ok_or("missing graph sheet_id")?);
    Ok((app, ds_id, gs_id))
}

#[test]
fn w6_mv_pcr_cluster_two_group_factorial_and_fit() -> Result<(), String> {
    let (mut app, ds_id, _gs_id) = make_9col_mv_app()?;

    // 1. Analyze picker PCR inline controls & R10 outcome gating.
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc, &ds_id));
    app.canvas_dialogs.analyze.select_catalog_entry("stats.pcr");
    let snap_an = inspect_dialog(&app);
    assert!(dialog_node(&snap_an, "analyze.pca.pred.0").is_some());
    assert!(dialog_node(&snap_an, "analyze.pcr.outcome.0").is_some());
    app.canvas_dialogs.analyze.toggle_pca_predictor(2);
    let snap_an2 = inspect_dialog(&app);
    assert_eq!(dialog_node(&snap_an2, "analyze.pcr.outcome.2").map(|n| n.enabled), Some(false));
    assert_eq!(dialog_node(&snap_an2, "analyze.pcr.outcome.3").map(|n| n.enabled), Some(true));
    app.canvas_dialogs.close_dialog();

    // 2. Two-group & Factorial ANOVA MV selectors (>6 cols).
    let tg = app
        .execute_command(
            "analysis.run",
            json!({ "source_sheet_id": ds_id.as_str(), "kind": "unpaired_t", "mv_group_column": 1, "mv_response_column": 8 }),
        )
        .map_err(|e| e.to_string())?;
    let tg_id = SheetId::from(tg.payload["sheet_id"].as_str().ok_or("missing tg sheet")?);
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc, &tg_id));
    let snap_tg = inspect_dialog(&app);
    assert!(dialog_node(&snap_tg, "edit.dataset.8").is_some(), "expected >6 dataset buttons rendered");
    assert!(dialog_node(&snap_tg, "edit.two_group.welch").is_some());
    assert!(dialog_node(&snap_tg, "edit.two_group.group.1").is_some());
    assert!(dialog_node(&snap_tg, "edit.two_group.resp.8").is_some());
    app.canvas_dialogs.close_dialog();

    let fac = app
        .execute_command(
            "analysis.run",
            json!({ "source_sheet_id": ds_id.as_str(), "kind": "two_way_anova", "multifactor_columns": [1], "response_column": 8 }),
        )
        .map_err(|e| e.to_string())?;
    let fac_id = SheetId::from(fac.payload["sheet_id"].as_str().ok_or("missing fac sheet")?);
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc, &fac_id));
    let snap_fac = inspect_dialog(&app);
    assert!(dialog_node(&snap_fac, "edit.fac.resp.8").is_some());
    assert!(dialog_node(&snap_fac, "edit.fac.col.1").is_some());
    app.canvas_dialogs.close_dialog();

    // 3. Clustering controls & Fit MV selectors on fit.tab.model.
    let cl = app.execute_command("analysis.run", json!({ "source_sheet_id": ds_id.as_str(), "kind": "clustering" })).map_err(|e| e.to_string())?;
    let cl_id = SheetId::from(cl.payload["sheet_id"].as_str().ok_or("missing clust sheet")?);
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc, &cl_id));
    let snap_cl = inspect_dialog(&app);
    for id in [
        "edit.cluster.k_means_k.dec",
        "edit.cluster.k_means_k.inc",
        "edit.cluster.advanced_toggle",
        "edit.cluster.dist.cosine",
        "edit.cluster.link.single",
        "edit.cluster.link.wpgma",
        "edit.cluster.link.centroid",
        "edit.cluster.link.median",
    ] {
        assert!(dialog_node(&snap_cl, id).is_some(), "missing cluster control {id}");
    }
    assert!(dialog_node(&snap_cl, "edit.cluster.k_means_auto").is_none(), "duplicate k_means_auto checkbox must be removed");
    assert!(dialog_node(&snap_cl, "edit.cluster.k_sweep_max.inc").is_none(), "k_sweep_max must start collapsed under Advanced");
    assert_eq!(try_toggle_edit_params_click(&mut app, "edit.cluster.k_means_auto").map_err(|e| e.to_string())?, None);
    app.canvas_dialogs.close_dialog();

    let fit = app
        .execute_command(
            "analysis.run",
            json!({
                "source_sheet_id": ds_id.as_str(),
                "kind": "nonlinear_regression",
                "equation_id": "straight_line",
                "mv_x_columns": [2],
                "mv_y_column": 3,
                "mv_group_columns": [1],
            }),
        )
        .map_err(|e| e.to_string())?;
    let fit_id = SheetId::from(fit.payload["sheet_id"].as_str().ok_or("missing fit sheet")?);
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc, &fit_id));
    let snap_fit = inspect_dialog(&app);
    assert!(dialog_node(&snap_fit, "fit.tab.model").is_some());
    assert!(dialog_node(&snap_fit, "fit.mv.x.2").is_none(), "MV mapping grid should live on Data tab, not duplicated on Model");
    app.canvas_dialogs.edit_params.active_tab = String::from("data");
    let snap_fit_data = inspect_dialog(&app);
    assert!(dialog_node(&snap_fit_data, "fit.mv.x.2").is_some());
    assert!(dialog_node(&snap_fit_data, "fit.mv.y.3").is_some());
    assert!(dialog_node(&snap_fit_data, "fit.mv.group.1").is_some());
    Ok(())
}

#[test]
fn w6_live_dialog_widget_clicks_table() -> Result<(), String> {
    let (mut app, ds_id, gs_id) = make_9col_mv_app()?;

    app.canvas_dialogs.open_import_reshape();
    let before = app.grid.import_reshape.subtract_blank_mean;
    assert!(apply_dialog_widget_click(&mut app, "import.subtract_blank_mean").map_err(|e| e.to_string())?.is_some());
    assert_eq!(app.grid.import_reshape.subtract_blank_mean, !before);

    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_convert_archetype(&doc, &ds_id));
    assert!(apply_dialog_widget_click(&mut app, "convert.allow_lossy").map_err(|e| e.to_string())?.is_some());
    assert!(apply_dialog_widget_click(&mut app, "convert.preview_only").map_err(|e| e.to_string())?.is_some());

    assert!(app.canvas_dialogs.open_apply_style_from(&doc, &gs_id));
    let before_pal = app.canvas_dialogs.apply_style.clone_palette;
    assert!(apply_dialog_widget_click(&mut app, "apply_style.clone_palette").map_err(|e| e.to_string())?.is_some());
    assert_eq!(app.canvas_dialogs.apply_style.clone_palette, !before_pal);
    let before_marks = app.canvas_dialogs.apply_style.clone_marks_and_annotations;
    assert!(apply_dialog_widget_click(&mut app, "apply_style.clone_marks_and_annotations").map_err(|e| e.to_string())?.is_some());
    assert_eq!(app.canvas_dialogs.apply_style.clone_marks_and_annotations, !before_marks);

    assert!(apply_dialog_widget_click(&mut app, "dead.legacy.widget_id").map_err(|e| e.to_string())?.is_none());
    app.canvas_dialogs.close_dialog();
    Ok(())
}

#[test]
fn w6_transform_axes_text_sync_and_heatmap_spawn() -> Result<(), String> {
    use curvebook_doc::{TableKind, TransformAnalysisSpec};

    let (mut app, ds_id, gs_id) = make_9col_mv_app()?;
    let vp = ViewportMetrics::default();

    // 1. Transform SelectAndTransform text sync & commit.
    let sel = app
        .execute_command("analysis.run", json!({ "source_sheet_id": ds_id.as_str(), "kind": "select_and_transform" }))
        .map_err(|e| e.to_string())?;
    let sel_id = SheetId::from(sel.payload["sheet_id"].as_str().ok_or("missing select sheet")?);
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc, &sel_id));
    if let Some(d) = &mut app.canvas_dialogs.edit_params.draft {
        d.update_kind(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: TableKind::Grouped,
            derived_columns: Vec::new(),
            complete_rows_only: false,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: None,
        }));
    }
    let col2_title = match app.document().data_sheet(&ds_id).map(|ds| &ds.archetype) {
        Some(curvebook_doc::TableArchetype::MultipleVariables(mv)) => mv.variables[2].title.clone(),
        _ => String::from("Var 3"),
    };
    let filter_expr = format!("[{col2_title}] >= 10");
    app.focus_widget_id = Some(String::from("edit.transform.filter_formula"));
    let ev_filter = dispatch_ui_event(&mut app, UiInputEvent::TextInput { text: filter_expr.clone() }, vp)?;
    assert!(ev_filter.handled, "expected edit.transform.filter_formula TextInput handled, got {ev_filter:?}");
    commit_edit_params_action(&mut app, "ok").map_err(|e| e.to_string())?;
    let rs_sel = app.document().result_sheet(&sel_id).ok_or("missing sel rs")?;
    assert!(matches!(
        &rs_sel.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            target_archetype: TableKind::Grouped,
            filter_formula: Some(f),
            ..
        }) if f == &filter_expr
    ));

    // 2. Graph Inspector open targeting Y2 + correlation heatmap spawn on commit.
    let insp =
        crate::control_io::dispatch_ui_command(&mut app, "ui.inspector.open", &json!({ "sheet_id": gs_id.as_str(), "tab": "axes", "axis": "y2" }))?
            .ok_or("missing inspector open payload")?;
    assert_eq!(insp["inspector_open"], json!(true));
    assert_eq!(insp["tab"], json!("axes"));
    assert_eq!(insp["axis"], json!("Y2"));

    let corr =
        app.execute_command("analysis.run", json!({ "source_sheet_id": ds_id.as_str(), "kind": "correlation_matrix" })).map_err(|e| e.to_string())?;
    let corr_id = SheetId::from(corr.payload["sheet_id"].as_str().ok_or("missing corr sheet")?);
    let graphs_before = app.document().graph_sheets.len();
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc, &corr_id));
    app.canvas_dialogs.edit_params.mv_corr.correlation_heatmap = true;
    commit_edit_params_action(&mut app, "ok").map_err(|e| e.to_string())?;
    assert_eq!(app.document().graph_sheets.len(), graphs_before + 1);
    assert!(app.document().graph_sheets.iter().any(|g| {
        g.spec.primary_source_sheet_id == corr_id && g.spec.kind == curvebook_doc::GraphKind::Diagnostic(curvebook_doc::DiagnosticPlotKind::Heatmap)
    }));
    Ok(())
}
