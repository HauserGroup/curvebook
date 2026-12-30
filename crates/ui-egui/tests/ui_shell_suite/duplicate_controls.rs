#![forbid(unsafe_code)]

//! `R27.1` 1b (`U10`) automated duplicate-control workspace gate tests:
//! verifies [`check_duplicate_workspace_controls`] rejects same-target duplicate actions,
//! accepts distinct targets, distinct options/presets, and documented intentional exceptions,
//! and passes cleanly across all inventoried CurveBook workspace surfaces.

use crate::prelude::*;
use curvebook_ui_egui::egui_shell::FrameInspectNodeMeta;
use curvebook_ui_egui::egui_shell::driver::check_duplicate_workspace_controls;
use egui::Id;

type DynRes = Result<(), Box<dyn std::error::Error>>;

fn make_button(widget_id: &str, label: &str, command_id: Option<&str>, value: Option<serde_json::Value>, x: f32) -> FrameInspectNodeMeta {
    let rect = Rect::from_min_size(pos2(x, 12.0), vec2(96.0, 28.0));
    FrameInspectNodeMeta {
        egui_id: Id::unique(widget_id),
        accesskit_id: egui::accesskit::NodeId(1),
        widget_id: widget_id.to_owned(),
        role: String::from("button"),
        label: label.to_owned(),
        command_id: command_id.map(str::to_owned),
        value,
        enabled: true,
        disabled_reason: None,
        unclipped_rect: rect,
        clipped_rect: rect,
        z_layer: ZLayer::Workspace,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    }
}

#[test]
fn duplicate_control_gate_rejects_same_target_and_accepts_distinct_targets_options_and_exemptions() {
    // 1. Reject two Parameters controls targeting the same result in single-pane mode.
    let mut dup_params = FrameInspectMeta::default();
    dup_params.record(make_button("inspector.result.edit_params", "Edit Parameters…", Some("ui.editParams.open"), None, 10.0));
    dup_params.record(make_button("result.edit_params", "Edit Parameters", Some("ui.editParams.open"), None, 140.0));
    let violations = check_duplicate_workspace_controls(&dup_params);
    assert_eq!(violations.len(), 1, "expected 1 duplicate violation for same-target Parameters, got {violations:?}");
    assert_eq!(violations[0].check, "duplicate_workspace_control");
    assert!(violations[0].detail.contains("ui.editParams.open"), "unexpected detail: {}", violations[0].detail);

    // 2. Reject two Parameters controls with identical explicit target sheet_id even in split view.
    let mut dup_explicit = FrameInspectMeta::default();
    dup_explicit.record(make_button("split.header.secondary", "Split Pane Header", None, None, 0.0));
    dup_explicit.record(make_button(
        "inspector.result.edit_params",
        "Edit Parameters…",
        Some("ui.editParams.open"),
        Some(json!({ "sheet_id": "res-1" })),
        10.0,
    ));
    dup_explicit.record(make_button(
        "result.edit_params",
        "Edit Parameters",
        Some("ui.editParams.open"),
        Some(json!({ "sheet_id": "res-1" })),
        140.0,
    ));
    assert_eq!(
        check_duplicate_workspace_controls(&dup_explicit).len(),
        1,
        "matching explicit sheet_id must be rejected even when split view is open"
    );

    // 3. Accept two Parameters controls targeting DIFFERENT results (explicit target or split fallback).
    let mut diff_targets = FrameInspectMeta::default();
    diff_targets.record(make_button(
        "inspector.result.edit_params",
        "Edit Parameters…",
        Some("ui.editParams.open"),
        Some(json!({ "sheet_id": "res-1" })),
        10.0,
    ));
    diff_targets.record(make_button(
        "result.edit_params",
        "Edit Parameters",
        Some("ui.editParams.open"),
        Some(json!({ "sheet_id": "res-2" })),
        140.0,
    ));
    assert!(check_duplicate_workspace_controls(&diff_targets).is_empty(), "distinct result sheet targets must be accepted");

    let mut split_fallback = FrameInspectMeta::default();
    split_fallback.record(make_button("split.header.secondary", "Split Pane Header", None, None, 0.0));
    split_fallback.record(make_button("inspector.result.edit_params", "Edit Parameters…", Some("ui.editParams.open"), None, 10.0));
    split_fallback.record(make_button("result.edit_params", "Edit Parameters", Some("ui.editParams.open"), None, 140.0));
    assert!(
        check_duplicate_workspace_controls(&split_fallback).is_empty(),
        "split-pane local Parameters fallback must be accepted when split view is active"
    );

    // 4. Accept distinct preset widths (85 mm vs. 114 mm) and reject duplicate same-width presets.
    let mut distinct_presets = FrameInspectMeta::default();
    distinct_presets.record(make_button("inspector.layout.preset.85", "85 mm", Some("ui.canvas.applyPreset"), None, 10.0));
    distinct_presets.record(make_button("inspector.layout.preset.114", "114 mm", Some("ui.canvas.applyPreset"), None, 140.0));
    assert!(check_duplicate_workspace_controls(&distinct_presets).is_empty(), "distinct preset widths (85 mm vs 114 mm) must be accepted");

    let mut dup_presets = FrameInspectMeta::default();
    dup_presets.record(make_button("center.canvas_preset", "130 mm", Some("ui.canvas.applyPreset"), None, 10.0));
    dup_presets.record(make_button("inspector.layout.preset.130", "130 mm", Some("ui.canvas.applyPreset"), None, 140.0));
    assert_eq!(check_duplicate_workspace_controls(&dup_presets).len(), 1, "identical preset width (130 mm + 130 mm) must be rejected");

    // 5. Accept Data Analyzed (`toolbar.change_data`) alongside Analyze (`toolbar.analyze`).
    let mut change_vs_analyze = FrameInspectMeta::default();
    change_vs_analyze.record(make_button("toolbar.change_data", "Data Analyzed", Some("ui.analyze.open"), None, 10.0));
    change_vs_analyze.record(make_button("toolbar.analyze", "Analyze…", Some("ui.analyze.open"), None, 140.0));
    assert!(check_duplicate_workspace_controls(&change_vs_analyze).is_empty(), "Data Analyzed vs Analyze must be accepted");

    // 6. Accept documented contextual remediation exceptions alongside toolbar.edit_params.
    let mut exemptions = FrameInspectMeta::default();
    exemptions.record(make_button("toolbar.edit_params", "Edit Parameters…", Some("ui.editParams.open"), None, 10.0));
    exemptions.record(make_button("result.diagnostic_banner.constraints", "Constraints", Some("ui.editParams.open"), None, 140.0));
    exemptions.record(make_button("result.ambiguity_callout.constraints", "Constraints", Some("ui.editParams.open"), None, 260.0));
    exemptions.record(make_button("result.failed.edit_params", "Edit Parameters…", Some("ui.editParams.open"), None, 380.0));
    exemptions.record(make_button("toolbar.analyze", "Analyze…", Some("ui.analyze.open"), None, 500.0));
    exemptions.record(make_button("result.imported.rerun_analysis", "Re-run as a CurveBook analysis", Some("ui.analyze.open"), None, 620.0));
    exemptions.record(make_button("nav.collapse_rail", "Project Navigator", Some("ui.navigator.toggle"), None, 740.0));
    exemptions.record(make_button("inspector.collapse_rail", "Format Inspector", Some("ui.inspector.toggle"), None, 820.0));
    exemptions.record(make_button("gallery.close", "Close Gallery", Some("ui.gallery.toggle"), None, 900.0));
    exemptions.record(make_button("status.gallery", "Gallery", Some("ui.gallery.toggle"), None, 940.0));
    exemptions.record(make_button("status.kind.data", "Data", Some("sheet.select"), None, 980.0));
    exemptions.record(make_button("status.sheet_switcher", "Sheet 1", Some("sheet.select"), None, 1020.0));
    assert!(
        check_duplicate_workspace_controls(&exemptions).is_empty(),
        "documented contextual remediation and footer cluster exceptions must be accepted"
    );

    // 7. `toolbar.*` catalogue controls are exempt against workspace surfaces (`I4.4` / `U10`),
    // while intra-band toolbar duplicates and non-toolbar workspace duplicates are rejected.
    for (a_id, b_id, cmd) in
        [("toolbar.export_figure", "inspector.graph.export_fig", "ui.export.figure.open"), ("toolbar.new", "nav.new.data", "sheet.createData")]
    {
        let mut meta = FrameInspectMeta::default();
        meta.record(make_button(a_id, "Toolbar Action", Some(cmd), None, 10.0));
        meta.record(make_button(b_id, "Workspace Action", Some(cmd), None, 140.0));
        assert!(check_duplicate_workspace_controls(&meta).is_empty(), "toolbar `{a_id}` must be exempt against workspace `{b_id}` for `{cmd}`");
    }

    {
        let mut intra = FrameInspectMeta::default();
        intra.record(make_button("toolbar.sort_change", "Sort", Some("ui.table.sortRowsAsc"), None, 10.0));
        intra.record(make_button("toolbar.sort_data", "Sort", Some("ui.table.sortRowsAsc"), None, 140.0));
        let violations = check_duplicate_workspace_controls(&intra);
        assert_eq!(violations.len(), 1, "intra-band toolbar duplicate must be rejected: {violations:?}");
        assert_eq!(violations[0].check, "duplicate_toolbar_control");
    }

    for (a_id, b_id, cmd) in [
        ("center.export_figure", "inspector.graph.export_fig", "ui.export.figure.open"),
        ("center.rulers", "status.rulers", "ui.rulers.toggle"),
        ("center.new_data", "nav.new.data", "sheet.createData"),
        ("center.new_graph", "nav.header.new.graphs", "graph.create"),
    ] {
        let mut meta = FrameInspectMeta::default();
        meta.record(make_button(a_id, "Action A", Some(cmd), None, 10.0));
        meta.record(make_button(b_id, "Action B", Some(cmd), None, 140.0));
        assert_eq!(check_duplicate_workspace_controls(&meta).len(), 1, "duplicate `{cmd}` across `{a_id}` and `{b_id}` must be rejected");
    }
}

#[test]
fn duplicate_control_gate_passes_across_all_inventoried_workspace_surfaces() -> DynRes {
    let vp = ViewportMetrics::new(1440.0, 900.0, 1.0);

    // 1. Empty Workspace (Welcome Hub)
    {
        let mut app = UiApp::from_session(Session::from_document(ProjectDocument::new("Empty U10")?));
        app.sync_views();
        let driver = make_shell_driver(app, vp);
        let dups = check_duplicate_workspace_controls(driver.frame_meta());
        assert!(dups.is_empty(), "EmptyWorkspace duplicate controls: {dups:?}");
        assert_clean_parity(&driver, "u10 empty workspace")?;
    }

    // 2. DataStructured (XY) with Navigator expanded AND collapsed
    {
        let (doc, xy_id) = seed_xy_doc(
            "U10 XY",
            "xy-u10",
            "Dose Response",
            "Log[M]",
            &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0],
            &[("Response", &[5.0, 12.0, 48.0, 86.0, 96.0, 99.0])],
        )?;
        let mut app = UiApp::from_session(Session::from_document(doc));
        let _ = app.execute_command("sheet.select", json!({ "sheet_id": xy_id.as_str() }))?;
        app.sync_views();
        let driver = make_shell_driver(app.clone(), vp);
        let dups = check_duplicate_workspace_controls(driver.frame_meta());
        assert!(dups.is_empty(), "DataStructured (nav open) duplicate controls: {dups:?}");
        assert_clean_parity(&driver, "u10 data structured (nav open)")?;

        // Collapsed Navigator layout (`U10` clean with Navigator collapsed)
        let mut collapsed_app = app;
        collapsed_app.nav.navigator_open = false;
        collapsed_app.sync_views();
        let driver_collapsed = make_shell_driver(collapsed_app, vp);
        let dups = check_duplicate_workspace_controls(driver_collapsed.frame_meta());
        assert!(dups.is_empty(), "DataStructured (nav collapsed) duplicate controls: {dups:?}");
        assert_clean_parity(&driver_collapsed, "u10 data structured (nav collapsed)")?;
    }

    // 3. Multiple Variables
    {
        let mut app = UiApp::from_session(Session::from_document(ProjectDocument::new("U10 MV")?));
        let _ = app.execute_command("sheet.createData", json!({ "sheet_id": "mv-u10", "title": "MV Table", "kind": "multiple_variables" }))?;
        let _ = app.execute_command("sheet.select", json!({ "sheet_id": "mv-u10" }))?;
        app.sync_views();
        let driver = make_shell_driver(app, vp);
        let dups = check_duplicate_workspace_controls(driver.frame_meta());
        assert!(dups.is_empty(), "MultipleVariables duplicate controls: {dups:?}");
        assert_clean_parity(&driver, "u10 multiple variables")?;
    }

    // 4. ResultSheet (One-Way ANOVA) with Interpret panel open + 5. GraphSheet + 6. LayoutSheet + 7. InfoSheet + 8. Split View
    {
        let (mut doc, col_id) = seed_column_doc(
            "U10 Full Project",
            "col-u10",
            "Groups",
            ColumnDesignHint::UnpairedReplicates,
            &[("Control", &[10.1, 10.4, 9.9, 10.2]), ("Treated", &[15.2, 15.8, 14.9, 15.5]), ("High", &[20.1, 20.5, 19.8, 20.3])],
        )?;
        let info_id = SheetId::try_new("info-u10")?;
        doc.add_info_sheet(InfoSheet::new_preseeded(info_id.clone(), "Experiment Info")?)?;

        let mut app = UiApp::from_session(Session::from_document(doc));
        let _ = app.execute_command("graph.create", json!({ "sheet_id": "graph-u10", "data_sheet_id": col_id.as_str(), "title": "Groups Graph" }))?;
        let _ = app.execute_command("layout.create", json!({ "sheet_id": "layout-u10", "title": "Figure 1" }))?;
        let _ = app.execute_command(
            "analysis.run",
            json!({ "sheet_id": "res-anova-u10", "source_sheet_id": col_id.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
        )?;
        let _ =
            app.execute_command("analysis.run", json!({ "sheet_id": "res-ttest-u10", "source_sheet_id": col_id.as_str(), "kind": "unpaired_t" }))?;

        for (label, sid) in [
            ("u10 result sheet", "res-anova-u10"),
            ("u10 graph sheet", "graph-u10"),
            ("u10 layout sheet", "layout-u10"),
            ("u10 info sheet", info_id.as_str()),
        ] {
            let mut surface_app = app.clone();
            let _ = surface_app.execute_command("sheet.select", json!({ "sheet_id": sid }))?;
            surface_app.sync_views();
            let driver = make_shell_driver(surface_app, vp);
            let dups = check_duplicate_workspace_controls(driver.frame_meta());
            assert!(dups.is_empty(), "{label} duplicate controls: {dups:?}");
            assert_clean_parity(&driver, label)?;
        }

        // Split Comparison: two distinct Result sheets side by side
        let mut split_results = app.clone();
        let _ = split_results.execute_command("sheet.select", json!({ "sheet_id": "res-anova-u10" }))?;
        split_results.split.enabled = true;
        split_results.split.primary_sheet_id = Some(SheetId::try_new("res-anova-u10")?);
        split_results.split.secondary_sheet_id = Some(SheetId::try_new("res-ttest-u10")?);
        split_results.sync_views();
        let driver_split = make_shell_driver(split_results, vp);
        let dups = check_duplicate_workspace_controls(driver_split.frame_meta());
        assert!(dups.is_empty(), "Split (Result + Result) duplicate controls: {dups:?}");
        assert_clean_parity(&driver_split, "u10 split result + result")?;

        // Split Comparison: Data + Graph
        let mut split_dg = app;
        let _ = split_dg.execute_command("sheet.select", json!({ "sheet_id": col_id.as_str() }))?;
        split_dg.split.enabled = true;
        split_dg.split.primary_sheet_id = Some(col_id);
        split_dg.split.secondary_sheet_id = Some(SheetId::try_new("graph-u10")?);
        split_dg.sync_views();
        let driver_dg = make_shell_driver(split_dg, vp);
        let dups = check_duplicate_workspace_controls(driver_dg.frame_meta());
        assert!(dups.is_empty(), "Split (Data + Graph) duplicate controls: {dups:?}");
        assert_clean_parity(&driver_dg, "u10 split data + graph")?;
    }

    Ok(())
}

#[test]
fn page_layout_composer_focuses_inspector_uses_preset_dropdown_and_unicode_ellipsis() -> TestRes {
    use curvebook_ui_egui::egui_shell::trailing_studio::{StudioContextSurface, resolve_studio_surface};
    use curvebook_ui_egui::workspace_nav::ActiveWorkspacePane;

    let mut app = ShellFixture::rich_workspace_app();
    app.execute_command("sheet.select", json!({ "sheet_id": "ls-fig" })).map_err(|e| e.to_string())?;
    app.nav.inspector_open = false;
    app.egui_views.trailing_collapsed_rail = true;
    app.sync_views();

    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);
    assert!(!driver.state().app.has_open_modal());

    // Clicking toolbar.layout_composer opens/focuses the right-hand Page Layout Composer Inspector (no duplicate modal).
    driver.click_widget_id("toolbar.layout_composer")?;
    assert!(!driver.state().app.has_open_modal(), "toolbar.layout_composer must not pop a redundant duplicate modal");
    assert!(driver.state().app.nav.inspector_open && !driver.state().views.trailing_collapsed_rail, "Inspector must open");
    assert_eq!(driver.state().app.nav.active_pane, ActiveWorkspacePane::Inspector);
    assert_eq!(resolve_studio_surface(&driver.state().app), StudioContextSurface::PageLayoutComposer);

    // Width & Page Presets uses a single combobox dropdown instead of a wrapping 5-chip cloud (V7.4).
    let preset_dd = driver.frame_meta().find_by_widget_id("inspector.layout.preset").ok_or("missing inspector.layout.preset dropdown")?;
    assert_eq!(preset_dd.role, "combobox");
    assert!(
        driver.frame_meta().find_by_widget_id("inspector.layout.preset.85mm").is_none(),
        "preset options must live inside the dropdown popup, not a wrapping chip cloud"
    );
    driver.click_widget_id("inspector.layout.preset")?;
    driver.click_widget_id("inspector.layout.preset.a4")?;
    let spec_after_a4 = &driver.state().app.document().layout_sheet(&SheetId::new("ls-fig")).ok_or("ls-fig")?.spec;
    assert!((spec_after_a4.width - 210.0).abs() < 1.0, "expected A4 width 210 mm, got {}", spec_after_a4.width);

    // Equalize Scaling button uses Unicode ellipsis U+2026 (`I6.3`), never ASCII `...`.
    let eq_btn = driver.frame_meta().find_by_widget_id("inspector.layout.equalize_scaling").ok_or("missing inspector.layout.equalize_scaling")?;
    assert_eq!(eq_btn.label, "Equalize Scaling\u{2026}");
    assert!(!eq_btn.label.ends_with("..."));
    Ok(())
}
