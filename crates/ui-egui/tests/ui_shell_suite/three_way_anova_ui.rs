//! End-to-end GUI shell tests for Three-Way ANOVA (`2×2×R` Grouped and 3-factor Multiple Variables)
//! picker controls, Design tab toggle/summary, and Repeated Measures `[bool; 3]` factor toggles.

use crate::prelude::*;
use curvebook_doc::{RepeatedMeasuresDesign, RmSphericityCorrection, ThreeWayColumnGrouping};
use curvebook_ui_egui::egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui;
use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
use egui::{RawInput, ViewportId, ViewportInfo};

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn make_grouped_four_col_sheet(id: &str, with_grouping: bool) -> Result<DataSheet, Box<dyn std::error::Error>> {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 3)?;
    grp.row_factor_title = String::from("Time");
    grp.column_factor_title = String::from("Drug x Dose");
    grp.row_titles = vec![String::from("0h"), String::from("12h"), String::from("24h")];
    if with_grouping {
        grp.three_way_grouping = Some(ThreeWayColumnGrouping {
            factor_1_name: String::from("Drug"),
            factor_1_levels: [String::from("Vehicle"), String::from("Compound")],
            factor_2_name: String::from("Dose"),
            factor_2_levels: [String::from("Low"), String::from("High")],
        });
    }
    let col_names = ["Vehicle:Low", "Vehicle:High", "Compound:Low", "Compound:High"];
    for (c, (ds, name)) in grp.data_sets.iter_mut().zip(col_names).enumerate() {
        ds.title = String::from(name);
        for r in 0..3 {
            for (s, cell) in ds.cells[r].iter_mut().enumerate() {
                let a = (c / 2) as f64;
                let b = (c % 2) as f64;
                let t = r as f64;
                let subj = s as f64;
                let jitter = (((s * 7 + c * 5 + r * 3) % 5) as f64 - 2.0) * 0.19;
                let val = 10.0 + 4.2 * a + 2.5 * b + 3.1 * t + 1.3 * a * b + 0.9 * a * t + 0.8 * subj + jitter;
                *cell = Cell::number(val);
            }
        }
    }
    Ok(DataSheet::new(SheetId::new(id), "Three-Way Grouped", TableArchetype::Grouped(grp))?)
}

#[test]
fn three_way_anova_grouped_picker_design_and_rm_end_to_end() -> BoxRes {
    let mut doc = ProjectDocument::new("Three-Way Grouped E2E")?;
    let ds_id = SheetId::new("grp-3w-e2e");
    doc.add_data_sheet(make_grouped_four_col_sheet("grp-3w-e2e", false)?)?;
    doc.select_in_navigator(&ds_id)?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc_snap, &ds_id));
    let mut drv = make_commit_driver(app);

    // Select Factorial ANOVA in Analyze Data... picker and enable Three-way ANOVA (2×2×R).
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    let tw_node = drv.frame_meta().find_by_widget_id("analyze.factorial.three_way").ok_or("missing analyze.factorial.three_way")?;
    assert!(tw_node.enabled, "analyze.factorial.three_way must be enabled on 4-column Grouped table");
    assert_eq!(tw_node.value, Some(json!(false)));
    drv.click_widget_id("analyze.factorial.three_way")?;
    assert!(drv.state().app.canvas_dialogs.analyze.factorial_three_way, "toggle must set factorial_three_way=true");

    // Advance into Parameters: Factorial / Multifactor ANOVA modal without bypassing.
    drv.click_widget_id("modal.ok")?;
    assert!(drv.state().app.canvas_dialogs.edit_params.pending_create);

    // Design tab: edit.fac.three_way is checked, enabled, and renders factor summary.
    let edit_tw = drv.frame_meta().find_by_widget_id("edit.fac.three_way").ok_or("missing edit.fac.three_way")?;
    assert!(edit_tw.enabled);
    assert_eq!(edit_tw.value, Some(json!(true)));
    let summary = drv.frame_meta().find_by_widget_id("edit.fac.three_way.summary").ok_or("missing edit.fac.three_way.summary")?;
    assert!(summary.label.contains("A1/A2") && summary.label.contains("B1/B2") && summary.label.contains("Time"), "got {}", summary.label);

    // Enable paired/matched and switch to Repeated Measures tab.
    drv.click_widget_id("edit.paired_or_matched")?;
    drv.click_widget_id("edit.tab.repeated_measures")?;

    let rm0 = drv.frame_meta().find_by_widget_id("edit.fac.rm3.0").ok_or("missing edit.fac.rm3.0")?;
    let rm1 = drv.frame_meta().find_by_widget_id("edit.fac.rm3.1").ok_or("missing edit.fac.rm3.1")?;
    let rm2 = drv.frame_meta().find_by_widget_id("edit.fac.rm3.2").ok_or("missing edit.fac.rm3.2")?;
    assert_eq!(rm0.value, Some(json!(false)));
    assert_eq!(rm1.value, Some(json!(false)));
    assert_eq!(rm2.value, Some(json!(true)));

    // Sphericity, REML, and fit_reml_on_missing must be enabled when any 3-way RM factor is checked.
    assert!(drv.frame_meta().find_by_widget_id("edit.fac.sphericity.gg").ok_or("missing gg")?.enabled);
    assert!(drv.frame_meta().find_by_widget_id("edit.rm.mixed_effects_reml").ok_or("missing reml")?.enabled);
    assert!(drv.frame_meta().find_by_widget_id("edit.fac.fit_reml_on_missing").ok_or("missing fit_reml_on_missing")?.enabled);

    // Check Factor B (rm3.1) as well -> [false, true, true] and pick Greenhouse-Geisser sphericity.
    drv.click_widget_id("edit.fac.rm3.1")?;
    drv.click_widget_id("edit.fac.sphericity.gg")?;
    assert_eq!(drv.frame_meta().find_by_widget_id("edit.fac.rm3.1").and_then(|n| n.value.clone()), Some(json!(true)));

    // Run analysis via OK button.
    drv.click_widget_id("modal.ok")?;

    let rs = drv
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|r| matches!(r.analysis.kind, AnalysisKind::FactorialAnova(_)))
        .ok_or("expected FactorialAnova result sheet")?;
    assert_eq!(rs.status, ResultStatus::UpToDate, "status={:?}", rs.status);
    assert_eq!(rs.title(), "Three-way ANOVA");
    let AnalysisKind::FactorialAnova(fac) = &rs.analysis.kind else {
        return Err("expected FactorialAnova".into());
    };
    assert!(fac.three_way);
    assert_eq!(fac.three_way_rm_factors, Some([false, true, true]));
    assert_eq!(fac.sphericity_correction, RmSphericityCorrection::GreenhouseGeisser);
    assert!(rs.tabs.iter().any(|t| t.title.contains("Three-Way ANOVA")), "tabs={:?}", rs.tabs.iter().map(|t| &t.title).collect::<Vec<_>>());
    assert!(rs.tabs.iter().any(|t| t.id == "rm-sphericity"), "expected three-way RM sphericity tab");
    Ok(())
}

#[test]
fn three_way_anova_auto_seed_toggle_off_and_disabled_guards() -> BoxRes {
    // 1. GroupedTable with three_way_grouping auto-seeds factorial_three_way = true.
    let mut doc = ProjectDocument::new("Three-Way Auto-Seed & Guards")?;
    let ds_grouped_tw = SheetId::new("grp-seeded");
    doc.add_data_sheet(make_grouped_four_col_sheet("grp-seeded", true)?)?;

    let grp3 = GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 2)?;
    let ds_grouped_3col = SheetId::new("grp-3col");
    doc.add_data_sheet(DataSheet::new(ds_grouped_3col.clone(), "Three Cols", TableArchetype::Grouped(grp3))?)?;

    let mut mv4 = MultipleVariablesTable::new(4, 6)?;
    mv4.variables[0].title = String::from("Strain");
    mv4.variables[0].role = VariableRole::Categorical;
    mv4.variables[1].title = String::from("Treatment");
    mv4.variables[1].role = VariableRole::Categorical;
    mv4.variables[2].title = String::from("Cohort");
    mv4.variables[2].role = VariableRole::Categorical;
    mv4.variables[3].title = String::from("Signal");
    mv4.variables[3].role = VariableRole::Continuous;
    let ds_mv4 = SheetId::new("mv-4");
    doc.add_data_sheet(DataSheet::new(ds_mv4.clone(), "MV 3-Factor", TableArchetype::MultipleVariables(mv4))?)?;

    let mut mv2 = MultipleVariablesTable::new(3, 4)?;
    mv2.variables[0].role = VariableRole::Label;
    mv2.variables[1].role = VariableRole::Categorical;
    mv2.variables[2].role = VariableRole::Continuous;
    let ds_mv2 = SheetId::new("mv-2nonlabel");
    doc.add_data_sheet(DataSheet::new(ds_mv2.clone(), "MV Too Few", TableArchetype::MultipleVariables(mv2))?)?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc_snap, &ds_grouped_tw));
    assert!(app.canvas_dialogs.analyze.factorial_three_way, "three_way_grouping must auto-seed factorial_three_way=true");

    let mut drv = make_commit_driver(app);
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    drv.click_widget_id("modal.ok")?;

    // Summary uses grouped three_way_grouping names & levels.
    let summary = drv.frame_meta().find_by_widget_id("edit.fac.three_way.summary").ok_or("missing summary")?;
    assert!(
        summary.label.contains("Drug")
            && summary.label.contains("Vehicle/Compound")
            && summary.label.contains("Dose")
            && summary.label.contains("Low/High"),
        "got {}",
        summary.label
    );

    // Enable RM, check labeled 3-way checkboxes, then uncheck all three to verify sync -> None.
    drv.click_widget_id("edit.paired_or_matched")?;
    drv.click_widget_id("edit.tab.repeated_measures")?;
    let rm0 = drv.frame_meta().find_by_widget_id("edit.fac.rm3.0").ok_or("missing rm3.0")?;
    let rm1 = drv.frame_meta().find_by_widget_id("edit.fac.rm3.1").ok_or("missing rm3.1")?;
    let rm2 = drv.frame_meta().find_by_widget_id("edit.fac.rm3.2").ok_or("missing rm3.2")?;
    assert!(rm0.label.contains("Drug"), "rm0={}", rm0.label);
    assert!(rm1.label.contains("Dose"), "rm1={}", rm1.label);
    assert!(rm2.label.contains("Time"), "rm2={}", rm2.label);

    // Unchecking the sole checked factor (rm3.2) clears three_way_rm_factors and repeated_measures.
    drv.click_widget_id("edit.fac.rm3.2")?;
    let draft = drv.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("missing draft")?;
    let AnalysisKind::FactorialAnova(f_after) = &draft.kind else {
        return Err("expected FactorialAnova".into());
    };
    assert_eq!(f_after.three_way_rm_factors, None);
    assert_eq!(f_after.repeated_measures, RepeatedMeasuresDesign::None);

    // Re-enable RM, then toggle edit.fac.three_way OFF and verify three_way_rm_factors clears.
    drv.click_widget_id("edit.paired_or_matched")?;
    drv.click_widget_id("edit.fac.three_way")?;
    let draft2 = drv.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("missing draft")?;
    let AnalysisKind::FactorialAnova(f_off) = &draft2.kind else {
        return Err("expected FactorialAnova".into());
    };
    assert!(!f_off.three_way);
    assert_eq!(f_off.three_way_rm_factors, None);
    drv.click_widget_id("modal.cancel")?;

    // 2. 3-column Grouped table disables analyze.factorial.three_way and edit.fac.three_way with reason.
    let doc_snap2 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_snap2, &ds_grouped_3col));
    sync_app_to_driver(&mut drv);
    assert!(!drv.state().app.canvas_dialogs.analyze.factorial_three_way);
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    let dis_pick = drv.frame_meta().find_by_widget_id("analyze.factorial.three_way").ok_or("missing analyze.factorial.three_way on 3col")?;
    assert!(!dis_pick.enabled);
    assert!(dis_pick.disabled_reason.as_deref().is_some_and(|r| r.contains('4')), "reason={:?}", dis_pick.disabled_reason);
    drv.click_widget_id("modal.ok")?;
    let dis_edit = drv.frame_meta().find_by_widget_id("edit.fac.three_way").ok_or("missing edit.fac.three_way on 3col")?;
    assert!(!dis_edit.enabled);
    assert!(dis_edit.disabled_reason.as_deref().is_some_and(|r| r.contains('4')), "reason={:?}", dis_edit.disabled_reason);
    drv.click_widget_id("modal.cancel")?;

    // 3. MV table with >= 3 non-label columns enables analyze.factorial.three_way; < 3 disables it.
    let doc_snap3 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_snap3, &ds_mv4));
    sync_app_to_driver(&mut drv);
    set_textbox(&mut drv, "analyze.search", "Factorial")?;
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    let mv_ok = drv.frame_meta().find_by_widget_id("analyze.factorial.three_way").ok_or("missing mv analyze.factorial.three_way")?;
    assert!(mv_ok.enabled, "MV table with 4 non-label columns must enable analyze.factorial.three_way");
    drv.click_widget_id("analyze.factorial.three_way")?;
    drv.click_widget_id("modal.ok")?;
    let mv_edit = drv.frame_meta().find_by_widget_id("edit.fac.three_way").ok_or("missing mv edit.fac.three_way")?;
    assert!(mv_edit.enabled && mv_edit.value == Some(json!(true)));
    let mv_summary = drv.frame_meta().find_by_widget_id("edit.fac.three_way.summary").ok_or("missing mv summary")?;
    assert!(
        mv_summary.label.contains("Strain") && mv_summary.label.contains("Treatment") && mv_summary.label.contains("Cohort"),
        "mv_summary={}",
        mv_summary.label
    );
    // Deselecting a factor column clears three_way and disables edit.fac.three_way until 3 factors are selected again.
    drv.click_widget_id("edit.fac.col.2")?;
    let mv_edit_dis = drv.frame_meta().find_by_widget_id("edit.fac.three_way").ok_or("missing mv edit.fac.three_way after deselect")?;
    assert!(!mv_edit_dis.enabled && mv_edit_dis.value == Some(json!(false)));
    assert!(mv_edit_dis.disabled_reason.as_deref().is_some_and(|r| r.contains('3')), "reason={:?}", mv_edit_dis.disabled_reason);
    drv.click_widget_id("modal.cancel")?;

    let doc_snap4 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_snap4, &ds_mv2));
    sync_app_to_driver(&mut drv);
    set_textbox(&mut drv, "analyze.search", "Factorial")?;
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    let mv_dis = drv.frame_meta().find_by_widget_id("analyze.factorial.three_way").ok_or("missing mv2 analyze.factorial.three_way")?;
    assert!(!mv_dis.enabled, "MV table with only 2 non-label columns must disable analyze.factorial.three_way");
    assert!(mv_dis.disabled_reason.is_some());
    Ok(())
}

fn draft_factorial(drv: &EguiHumanPathDriver<'static, ShellTestState>) -> Result<FactorialAnovaSpec, Box<dyn std::error::Error>> {
    match drv.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind) {
        Some(AnalysisKind::FactorialAnova(f)) => Ok(f.clone()),
        other => Err(format!("expected FactorialAnova, got {other:?}").into()),
    }
}

/// Every control that matches or unmatches a three-way design keeps the correction in step, on both
/// kinds of table and in either order of ticking.
#[test]
fn three_way_matching_controls_set_and_clear_the_sphericity_correction() -> BoxRes {
    let mut doc = ProjectDocument::new("Three-way matching")?;
    let grouped = SheetId::new("grp");
    doc.add_data_sheet(make_grouped_four_col_sheet("grp", false)?)?;
    let mut table = MultipleVariablesTable::new(4, 8)?;
    for (c, title) in ["Strain", "Treatment", "Cohort"].into_iter().enumerate() {
        table.variables[c].title = String::from(title);
        table.variables[c].role = VariableRole::Categorical;
    }
    table.variables[3].role = VariableRole::Continuous;
    let mv = SheetId::new("mv");
    doc.add_data_sheet(DataSheet::new(mv.clone(), "MV", TableArchetype::MultipleVariables(table))?)?;
    let mut drv = make_commit_driver(UiApp::from_session(Session::from_document(doc)));

    for (sheet, axis) in [(&grouped, RepeatedMeasuresDesign::RowFactorMatched), (&mv, RepeatedMeasuresDesign::None)] {
        let snapshot = drv.state().app.document().clone();
        assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&snapshot, sheet));
        sync_app_to_driver(&mut drv);
        set_textbox(&mut drv, "analyze.search", "Factorial")?;
        drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
        drv.click_widget_id("analyze.factorial.three_way")?;
        drv.click_widget_id("modal.ok")?;
        let unmatched = draft_factorial(&drv)?;
        assert_eq!((unmatched.three_way, unmatched.has_repeated_measures()), (true, false));

        drv.click_widget_id("edit.paired_or_matched")?;
        let matched = draft_factorial(&drv)?;
        assert_eq!(matched.three_way_rm_factors, Some([false, false, true]));
        assert_eq!((matched.repeated_measures, matched.sphericity_correction), (axis, RmSphericityCorrection::GreenhouseGeisser), "{sheet:?}");
        drv.click_widget_id("edit.paired_or_matched")?;
        assert_eq!(draft_factorial(&drv)?, unmatched, "{sheet:?}");
        drv.click_widget_id("edit.paired_or_matched")?;
        drv.click_widget_id("edit.tab.repeated_measures")?;
        drv.click_widget_id("edit.fac.rm3.0")?;
        assert_eq!(draft_factorial(&drv)?.three_way_rm_factors, Some([true, false, true]));
        drv.click_widget_id("edit.fac.rm3.0")?;
        drv.click_widget_id("edit.fac.rm3.2")?;
        assert_eq!(draft_factorial(&drv)?, unmatched, "{sheet:?}");
        drv.click_widget_id("modal.cancel")?;
    }

    // Matched first, three-way second.
    let snapshot = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&snapshot, &grouped));
    sync_app_to_driver(&mut drv);
    set_textbox(&mut drv, "analyze.search", "Factorial")?;
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    drv.click_widget_id("modal.ok")?;
    drv.click_widget_id("edit.paired_or_matched")?;
    drv.click_widget_id("edit.fac.three_way")?;
    let f = draft_factorial(&drv)?;
    assert_eq!((f.three_way, f.three_way_rm_factors), (true, Some([false, false, true])));
    assert_eq!(f.sphericity_correction, RmSphericityCorrection::GreenhouseGeisser);
    Ok(())
}

#[test]
fn three_way_anova_accesskit_and_visual_capture() -> BoxRes {
    let mut doc = ProjectDocument::new("Three-Way Visual QA")?;
    let ds_id = SheetId::new("grp-visual");
    doc.add_data_sheet(make_grouped_four_col_sheet("grp-visual", true)?)?;
    doc.select_in_navigator(&ds_id)?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.sync_views();
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc_snap, &ds_id));
    let mut drv = make_commit_driver(app);
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    drv.click_widget_id("modal.ok")?;

    let render_shot_and_inspect =
        |app: &UiApp, active_tab: &str, stem: &str| -> Result<curvebook_ui_egui::inspect::UiTreeSnapshot, Box<dyn std::error::Error>> {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.set_fonts(build_driver_font_definitions());
            let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
            tokens.apply_theme_to_ctx(&ctx);
            ctx.all_styles_mut(|style| {
                style.visuals.text_cursor.blink = false;
                style.scroll_animation = egui::style::ScrollAnimation::none();
                style.animation_time = 0.0;
            });
            let mut rasterizer = EguiSoftwareRasterizer::new();
            let mut views = EguiShellViewState::default();
            views.stats_modals.active_tab = active_tab.to_owned();
            let mut meta = FrameInspectMeta::new();
            let (w_pt, h_pt) = (1280.0_f32, 860.0_f32);
            let mut last_out: Option<egui::FullOutput> = None;
            for step_idx in 0..3 {
                if let Some(mut prev) = last_out.take() {
                    rasterizer.consume_textures_set(&mut prev.textures_delta);
                    rasterizer.consume_textures_free(&mut prev.textures_delta);
                }
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w_pt, h_pt))),
                    time: Some((step_idx + 1) as f64 / 60.0),
                    viewports: [(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })].into_iter().collect(),
                    ..Default::default()
                };
                let mut intents = PendingUiIntents::default();
                meta = FrameInspectMeta::new();
                let out = ctx.run_ui(raw, |ui| {
                    let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
                });
                last_out = Some(out);
            }
            let metrics = ViewportMetrics::new(f64::from(w_pt), f64::from(h_pt), 1.0);
            let ak_update = last_out.as_ref().and_then(|o| o.platform_output.accesskit_update.as_ref());
            let snap = build_ui_tree_snapshot_from_egui(app, &meta, ak_update, Some("dialog"), true, metrics);
            if let Ok(dir) = std::env::var("CURVEBOOK_PR8_SHOT_DIR") {
                let dir_path = PathBuf::from(dir);
                std::fs::create_dir_all(&dir_path)?;
                std::fs::write(dir_path.join(format!("{stem}_inspect.json")), serde_json::to_string_pretty(&snap)?)?;
                let mut out = last_out.take().ok_or("missing frame output")?;
                let target = RenderTargetSpec { width_px: w_pt as u32, height_px: h_pt as u32, dpi: 96 };
                let (png, _, _) = rasterizer
                    .render_egui_screenshot_png(
                        &ctx,
                        &mut out,
                        target,
                        ScreenshotRegionTarget::FullWindow,
                        EguiScreenshotRegions::default(),
                        tokens.surface_bg,
                    )
                    .map_err(|e| e.to_string())?;
                std::fs::write(dir_path.join(format!("{stem}.png")), png)?;
                out.textures_delta.clear();
            } else if let Some(mut out) = last_out.take() {
                out.textures_delta.clear();
            }
            Ok(snap)
        };

    // 1. Design tab with Three-way ANOVA enabled.
    let design_snap = render_shot_and_inspect(&drv.state().app, "experimental_design", "pr8_factorial_design_three_way")?;
    let tw_node = design_snap.find_widget("edit.fac.three_way").ok_or("missing edit.fac.three_way in ui_inspect")?;
    assert!(tw_node.enabled && tw_node.role == "checkbox" && tw_node.value == Some(json!(true)));
    let sum_node = design_snap.find_widget("edit.fac.three_way.summary").ok_or("missing edit.fac.three_way.summary in ui_inspect")?;
    assert!(matches!(sum_node.role.as_str(), "label" | "status"), "role={}", sum_node.role);
    assert!(sum_node.label.contains("Drug") && sum_node.label.contains("Dose") && sum_node.label.contains("Time"));

    // 2. Repeated Measures tab with 3-way RM checkboxes (`Dose` + `Time` checked, GG sphericity).
    drv.click_widget_id("edit.paired_or_matched")?;
    drv.click_widget_id("edit.tab.repeated_measures")?;
    drv.click_widget_id("edit.fac.rm3.1")?;
    drv.click_widget_id("edit.fac.sphericity.gg")?;

    let rm_snap = render_shot_and_inspect(&drv.state().app, "repeated_measures", "pr8_factorial_rm_three_way")?;
    for (wid, expected_checked, expected_factor) in
        [("edit.fac.rm3.0", false, "Drug"), ("edit.fac.rm3.1", true, "Dose"), ("edit.fac.rm3.2", true, "Time")]
    {
        let node = rm_snap.find_widget(wid).ok_or_else(|| format!("missing {wid} in ui_inspect"))?;
        assert_eq!(node.role, "checkbox");
        assert!(node.enabled);
        assert_eq!(node.value, Some(json!(expected_checked)));
        assert!(node.label.contains(expected_factor), "node={node:?}");
    }
    assert!(rm_snap.find_widget("edit.fac.sphericity.gg").ok_or("missing gg")?.enabled);
    assert!(rm_snap.find_widget("edit.rm.mixed_effects_reml").ok_or("missing reml")?.enabled);
    assert!(rm_snap.find_widget("edit.fac.fit_reml_on_missing").ok_or("missing fit_reml")?.enabled);
    Ok(())
}
