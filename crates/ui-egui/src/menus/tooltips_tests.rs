use std::collections::HashSet;

use serde_json::json;

use super::{
    TOOLBAR_BUTTONS, command_disabled_reason_for_app, command_tooltip, i18n, menu_bar_tooltips, toolbar_caption_command_id, toolbar_tooltips,
};
use crate::UiApp;

#[test]
fn toolbar_and_menu_tooltips_surface_summary_beginner_and_session_state() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.locale = String::from("de");

    let toolbar = toolbar_tooltips(&app);
    assert_eq!(toolbar.len(), TOOLBAR_BUTTONS.len());
    for entry in &toolbar {
        let formatted = entry.tooltip.format_tooltip();
        assert!(formatted.contains(entry.tooltip.summary));
        assert!(formatted.contains(entry.tooltip.beginner));
        assert!(!entry.caption.is_empty());
    }

    // German localized label appears in toolbar tooltip.
    let save_tip = command_tooltip(&app, "project.save").ok_or("missing project.save tooltip")?;
    assert_eq!(save_tip.localized_label, "Projekt speichern");
    assert!(save_tip.format_tooltip().contains("Projekt speichern"));
    assert!(save_tip.format_inline_tooltip().contains(save_tip.beginner));

    // Compositor quick buttons resolve cleanly.
    for cap in ["Analyze", "Format", "Commands", "Cmd+K"] {
        let cmd_id = toolbar_caption_command_id(cap).ok_or("missing caption mapping")?;
        let tip = command_tooltip(&app, cmd_id).ok_or("missing command tooltip")?;
        assert!(!tip.summary.is_empty());
        assert!(!tip.beginner.is_empty());
    }

    // Session `(spec.enabled)(session)` reflects state changes on graph/data commands.
    let axes_disabled = command_tooltip(&app, "graph.setAxes").ok_or("missing graph.setAxes tooltip")?;
    assert!(!axes_disabled.enabled);
    assert!(axes_disabled.format_tooltip().contains("[unavailable]"));

    app.execute_command("sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "title": "Assay", "auto_graph": true }))?;
    let axes_enabled = command_tooltip(&app, "graph.setAxes").ok_or("missing graph.setAxes tooltip")?;
    assert!(axes_enabled.enabled);

    app.hover_command_id = Some(String::from("analyze.run"));
    app.canvas_dialogs.open_command_palette();
    let (frame, w, h) = app.render_egui_shell_screenshot_png(
        crate::RenderTargetSpec { width_px: 480, height_px: 320, dpi: 96 },
        crate::inspect::ScreenshotRegionTarget::FullWindow,
    )?;
    assert!(w == 480 && h == 320 && frame.len() > 8);

    // Curated 10-menu bar exposes non-duplicate actions with non-empty summary & beginner guidance.
    let sections = menu_bar_tooltips(&app);
    assert_eq!(sections.len(), 10);
    let mut seen = HashSet::new();
    for sec in &sections {
        assert!(!sec.title.is_empty());
        for item in &sec.items {
            assert!(!item.summary.is_empty(), "empty summary for {}", item.command_id);
            assert!(!item.beginner.is_empty(), "empty beginner for {}", item.command_id);
            assert!(seen.insert(item.command_id), "duplicate menu command {}", item.command_id);
        }
    }
    assert!(seen.len() >= 60 && seen.len() <= 155, "expected curated menu size, got {}", seen.len());
    Ok(())
}

#[test]
fn r10_37_curated_menus_and_toolbar_specs() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "mv1", "kind": "multiple_variables", "title": "Cohort" }))?;
    app.execute_command("sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "title": "Assay", "auto_graph": true }))?;

    assert!(TOOLBAR_BUTTONS.iter().any(|b| b.id == "toolbar.export_figure" && b.command_id == "ui.export.figure.open"));
    assert!(!TOOLBAR_BUTTONS.iter().any(|b| b.id == "toolbar.export_svg"));

    let sections = menu_bar_tooltips(&app);
    let file = sections.iter().find(|s| s.menu_key == "menu.file").ok_or("missing menu.file")?;
    assert!(file.items.iter().any(|i| i.command_id == "ui.export.figure.open" && i.localized_label == "Figure\u{2026}"));
    assert!(file.items.iter().any(|i| i.command_id == "ui.canvas.preflight" && i.localized_label == "Check Before Export"));
    for removed in ["export.pdf", "export.png", "export.svg", "export.tiff"] {
        assert!(!file.items.iter().any(|i| i.command_id == removed), "duplicate `{removed}` in File menu");
    }
    for kept in [
        "ui.export.pptx.open",
        "ui.export.docx.open",
        "ui.export.tableCsv.open",
        "ui.export.allTablesCsv.open",
        "ui.export.resultsCsv.open",
        "analysis.exportJson",
        "ui.export.pzfx.open",
        "ui.export.archive.open",
        "result.generateReport",
        "project.saveTemplate",
    ] {
        assert!(file.items.iter().any(|i| i.command_id == kept), "missing `{kept}` in File menu");
    }

    let view = sections.iter().find(|s| s.menu_key == "menu.view").ok_or("missing menu.view")?;
    let gallery = view.items.iter().find(|i| i.command_id == "ui.gallery.toggle").ok_or("missing View > Gallery")?;
    assert_eq!(gallery.localized_label, "Gallery");

    let change = sections.iter().find(|s| s.menu_key == "menu.change").ok_or("missing menu.change")?;
    let rand = change.items.iter().find(|i| i.command_id == "ui.table.randomizeGroups").ok_or("missing Change > Randomize Groups")?;
    let sample = change.items.iter().find(|i| i.command_id == "ui.table.randomSampleRows").ok_or("missing Change > Sample Rows")?;
    assert_eq!(rand.localized_label, "Randomize Groups\u{2026}");
    assert_eq!(sample.localized_label, "Sample Rows\u{2026}");
    assert!(rand.enabled && sample.enabled);
    assert!(change.items.iter().any(|i| i.command_id == "ui.graph.bubblePlot.open"));
    assert!(change.items.iter().any(|i| i.command_id == "ui.inspector.openAxes"));

    let family = sections.iter().find(|s| s.menu_key == "menu.family").ok_or("missing menu.family")?;
    for req in ["ui.family.toggle", "ui.family.selectInNavigator", "ui.family.goToSource", "ui.family.goToDownstream"] {
        assert!(family.items.iter().any(|i| i.command_id == req), "missing `{req}` in Family menu");
    }

    let window = sections.iter().find(|s| s.menu_key == "menu.window").ok_or("missing menu.window")?;
    for req in ["ui.split.toggle", "ui.workspace.preset", "ui.workspace.reset", "ui.pane.cycle"] {
        assert!(window.items.iter().any(|i| i.command_id == req), "missing `{req}` in Window menu");
    }

    let emf_out = crate::control_io::dispatch_ui_command(&mut app, "ui.export.figure.open", &json!({ "format": "emf", "dpi": 600 }))?
        .ok_or("missing emf export payload")?;
    assert_eq!(emf_out["format"], "Emf");
    assert_eq!(app.canvas_dialogs.export_figure.format, crate::dialogs_canvas::ExportFigureFormat::Emf);
    assert_eq!(app.canvas_dialogs.export_figure.dpi, 600);

    let pdf_out = crate::control_io::dispatch_ui_command(&mut app, "ui.export.figure.open", &json!({ "format": "pdf" }))?
        .ok_or("missing pdf export payload")?;
    assert_eq!(pdf_out["format"], "Pdf");
    assert_eq!(app.canvas_dialogs.export_figure.format, crate::dialogs_canvas::ExportFigureFormat::Pdf);
    Ok(())
}

#[test]
fn cuc_15_cuc_5_localized_disabled_reasons_and_pzfx_modal_guard() {
    let mut app = UiApp::new();
    app.set_locale("de");
    for cmd in ["edit.undo", "edit.redo", "ui.editParams.open", "ui.formatPoints.open", "ui.layout.composer.open", "table.sortRows"] {
        assert_ne!(command_disabled_reason_for_app(&app, cmd), "", "missing localized reason for {cmd}");
    }
    assert_eq!(command_disabled_reason_for_app(&app, "edit.undo"), i18n::tr("de", "tooltip.disabled.nothing_undo"));
    assert_eq!(command_disabled_reason_for_app(&app, "ui.formatPoints.open"), i18n::tr("de", "tooltip.disabled.need_graph"));

    app.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::About;
    app.open_pzfx_export_confirm_dialog(curvebook_format::PzfxExportPreflight::default());
    assert_eq!(app.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::About);
}
