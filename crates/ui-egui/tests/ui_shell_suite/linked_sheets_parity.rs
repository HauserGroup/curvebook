//! PR 4 ("Parity" — §7 & §9.1 check #10) tests for Linked sheets:
//! context menu parity (`Show links for this sheet`, `Reveal in Navigator`, single-row
//! `Compare in Split View`), Navigator status badges + `2→` layout, and `F6` -> `FamilyStrip`
//! keyboard navigation (`↑`/`↓`, `Enter`/`Space`, `F2` rename with focus return, `Shift+F10`
//! in both panes without activating the menu bar).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook_doc::{ImportFilterSpec, ImportPlacementSpec, SheetOrigin, SheetSection};
use curvebook_ui_egui::egui_shell::driver::extract_rendered_text_runs;
use curvebook_ui_egui::egui_shell::leading_dock::{FamilyFocusTarget, NavigatorTreeNode};
use curvebook_ui_egui::interaction::PointerButton as UiPointerButton;
use curvebook_ui_egui::workspace_nav::NavigatorNestingMode;

use crate::prelude::*;

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn build_parity_family_app() -> Result<UiApp, Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("Linked Parity")?;
    let ds1 = DataSheet::new(SheetId::new("data-1"), "Dose Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4)?))?;
    let mut ds2 = DataSheet::new(SheetId::new("data-2"), "Control Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4)?))?;
    ds2.frozen = true;
    ds2.color_tag = Some(Rgba8::rgb(59, 130, 246));
    ds2.origin = Some(SheetOrigin {
        source_label: String::from("assay_plate.csv"),
        source_format: String::from("CSV"),
        merged_at: String::from("2026-01-01T00:00:00Z"),
    });
    let linked_range = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0));
    ds2.linked_regions.push(LinkedDataRegion::new(
        "lr-1",
        ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("data-1"),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: linked_range,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        linked_range,
        "Linked from Dose Data",
        None,
    ));

    let mut res1 = ResultSheet::new(AnalysisSpec::new("res-1", "data-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res1.analysis.custom_title = Some(String::from("4PL Fit"));
    res1.status = ResultStatus::Dirty;
    res1.color_tag = Some(Rgba8::rgb(239, 68, 68));

    let mut res_frozen = ResultSheet::new(AnalysisSpec::new("res-frozen", "data-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res_frozen.analysis.custom_title = Some(String::from("Locked Fit"));
    res_frozen.frozen = true;

    let mut g1 = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &ds1)?;
    g1.title = String::from("Combined Curve");
    g1.color_tag = Some(Rgba8::rgb(34, 197, 94));
    let mut s2 = g1.spec.series[0].clone();
    s2.source_sheet_id = SheetId::new("res-1");
    g1.spec.series.push(s2);

    let mut l1 = LayoutSheet::new(SheetId::new("layout-1"), "Figure 1", LayoutSpec::default())?;
    l1.spec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: SheetId::new("graph-1"),
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 80.0),
        scale_percent: 100.0,
        badge_override: None,
    });

    doc.data_sheets.extend([ds1, ds2]);
    doc.result_sheets.extend([res1, res_frozen]);
    doc.graph_sheets.push(g1);
    doc.layout_sheets.push(l1);
    doc.active_sheet_id = Some(SheetId::new("data-1"));
    doc.family_anchor_sheet_id = Some(SheetId::new("data-1"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = false;
    app.family_open = true;
    app.sync_views();
    Ok(app)
}

fn right_click_widget(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, widget_id: &str) -> BoxRes {
    let pos = widget_center(driver, widget_id)?;
    driver.click_at_button(pos, UiPointerButton::Secondary, Default::default())?;
    Ok(())
}

fn menu_file_has_focus(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> bool {
    driver.frame_meta().find_by_widget_id("menu.file").is_some_and(|m| driver.ctx().memory(|mem| mem.has_focus(m.egui_id)))
}

#[test]
fn linked_sheets_pr4_context_menu_actions_reveal_and_split_compare() -> BoxRes {
    let app = build_parity_family_app()?;
    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);

    // 1. Right-click a linked sheet row (`graph-1`) while `data-1` is open & scoped.
    right_click_widget(&mut driver, "family.node.graph-1")?;
    let show_links = driver.frame_meta().find_by_widget_id("nav.ctx.show_links_here").ok_or("missing nav.ctx.show_links_here")?;
    let reveal = driver.frame_meta().find_by_widget_id("nav.ctx.reveal_in_nav").ok_or("missing nav.ctx.reveal_in_nav")?;
    let compare = driver.frame_meta().find_by_widget_id("nav.ctx.compare_split").ok_or("missing nav.ctx.compare_split")?;
    let rename = driver.frame_meta().find_by_widget_id("nav.ctx.rename").ok_or("missing nav.ctx.rename")?;
    assert!(show_links.enabled && reveal.enabled && compare.enabled, "Linked sheets context items should be enabled for non-open row");
    assert!(
        show_links.clipped_rect.top() < reveal.clipped_rect.top()
            && reveal.clipped_rect.top() < compare.clipped_rect.top()
            && compare.clipped_rect.top() < rename.clipped_rect.top(),
        "Show links for this sheet & Reveal in Navigator must appear at the top of the context menu"
    );

    // Clicking Compare in Split View compares open sheet (`data-1`) with clicked row (`graph-1`).
    driver.click_widget_id("nav.ctx.compare_split")?;
    assert!(driver.state().app.split.enabled, "Split View must open from Linked sheets single-row Compare");
    assert_eq!(driver.state().app.split.secondary_sheet_id, Some(SheetId::from("graph-1")));
    driver.state_mut().app.split.enabled = false;
    driver.run_settled();

    // 2. Open `graph-1` via Linked sheets (`mode: "family"`), then right-click `graph-1` (now the open sheet):
    //    `Compare in Split View` must be disabled with a clear disabled_reason.
    driver.click_widget_id("family.node.graph-1")?;
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("graph-1")));
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("data-1")));

    right_click_widget(&mut driver, "family.node.graph-1")?;
    let compare_self = driver.frame_meta().find_by_widget_id("nav.ctx.compare_split").ok_or("missing disabled nav.ctx.compare_split")?;
    assert!(!compare_self.enabled, "Compare in Split View must be disabled when right-clicked row is the open sheet");
    let reason = compare_self.disabled_reason.as_deref().unwrap_or("");
    assert!(!reason.trim().is_empty(), "disabled Compare in Split View must provide a clear disabled_reason");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);

    // 3. Reveal in Navigator (Folder mode collapsed section): expands folder, focuses Navigator, keeps scope & open sheet intact.
    driver.state_mut().app.nav.set_section_collapsed(SheetSection::Analyses, true);
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_none(), "res-1 should be hidden while Results folder is collapsed");

    right_click_widget(&mut driver, "family.node.res-1")?;
    driver.click_widget_id("nav.ctx.reveal_in_nav")?;
    driver.run_settled();
    assert!(!driver.state().app.nav.is_section_collapsed(SheetSection::Analyses), "Reveal in Navigator must expand collapsed section");
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_some(), "Reveal in Navigator must make nav.sheet.res-1 visible");
    assert_eq!(driver.state().app.nav.active_pane, ActiveWorkspacePane::Navigator, "Reveal in Navigator must focus Navigator");
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Sheet(SheetId::from("res-1"))));
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("graph-1")), "Reveal must not change open sheet");
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("data-1")), "Reveal must not change scope");

    // 4. Reveal in Navigator (Nested mode collapsed parent): expands nested parent without changing scope.
    driver.state_mut().app.nav.nesting_mode = NavigatorNestingMode::NestedResultsUnderData;
    driver.state_mut().app.nav.set_nested_parent_collapsed(SheetId::from("data-1"), true);
    driver.state_mut().app.sync_views();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_none());

    right_click_widget(&mut driver, "family.node.res-1")?;
    driver.click_widget_id("nav.ctx.reveal_in_nav")?;
    driver.run_settled();
    assert!(!driver.state().app.nav.is_nested_parent_collapsed(&SheetId::from("data-1")));
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_some());
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("data-1")));

    // 5. Show links for this sheet switches scope via `mode: "navigator"`.
    right_click_widget(&mut driver, "family.node.res-1")?;
    driver.click_widget_id("nav.ctx.show_links_here")?;
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("res-1")));
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("res-1")));
    Ok(())
}

#[test]
fn linked_sheets_pr4_status_badges_and_multisource_layout() -> BoxRes {
    let app = build_parity_family_app()?;
    let driver = ShellFixture::driver_at(app, 1440.0, 900.0);

    // Check FamilyPaneNode carries badge fields cleanly.
    let ds2_node = driver.state().app.nav.family_nodes.iter().find(|n| n.sheet_id == SheetId::from("data-2")).ok_or("missing data-2 node")?;
    assert!(ds2_node.is_frozen && ds2_node.color_tag.is_some() && ds2_node.origin.is_some() && !ds2_node.link_colors.is_empty());

    let res_node = driver.state().app.nav.family_nodes.iter().find(|n| n.sheet_id == SheetId::from("res-1")).ok_or("missing res-1 node")?;
    assert!(res_node.is_dirty && res_node.color_tag.is_some());

    // Check rendered inspect metadata for badges + `2→` multi-source badge without clipping/overlap.
    let g_entry = driver.frame_meta().find_by_widget_id("family.node.graph-1").ok_or("missing family.node.graph-1")?;
    let g_val = g_entry.value.as_ref().ok_or("missing graph-1 value")?;
    assert_eq!(g_val.get("source_count").and_then(Value::as_u64), Some(2));
    assert_eq!(g_val.get("has_badges").and_then(Value::as_bool), Some(true));
    assert_eq!(g_val.get("has_color_tag").and_then(Value::as_bool), Some(true));
    let g_title_w = g_val.get("title_max_w_pt").and_then(Value::as_f64).unwrap_or(0.0);
    assert!(g_title_w >= 80.0, "graph-1 with color_tag + 2→ badge must retain ample title width, got {g_title_w}");

    let l_entry = driver.frame_meta().find_by_widget_id("family.node.layout-1").ok_or("missing family.node.layout-1")?;
    let l_val = l_entry.value.as_ref().ok_or("missing layout-1 value")?;
    assert_eq!(l_val.get("has_badges").and_then(Value::as_bool), Some(false));
    let l_title_w = l_val.get("title_max_w_pt").and_then(Value::as_f64).unwrap_or(0.0);
    assert!(l_title_w > g_title_w, "unbadged row must not lose title space to badge strip ({l_title_w} vs {g_title_w})");

    let ds2_entry = driver.frame_meta().find_by_widget_id("family.node.data-2").ok_or("missing family.node.data-2")?;
    let ds2_val = ds2_entry.value.as_ref().ok_or("missing data-2 value")?;
    assert_eq!(ds2_val.get("is_frozen").and_then(Value::as_bool), Some(true));
    assert_eq!(ds2_val.get("has_origin").and_then(Value::as_bool), Some(true));
    assert_eq!(ds2_val.get("has_link_colors").and_then(Value::as_bool), Some(true));
    assert_eq!(ds2_val.get("has_color_tag").and_then(Value::as_bool), Some(true));

    let res_entry = driver.frame_meta().find_by_widget_id("family.node.res-1").ok_or("missing family.node.res-1")?;
    let res_val = res_entry.value.as_ref().ok_or("missing res-1 value")?;
    assert_eq!(res_val.get("is_dirty").and_then(Value::as_bool), Some(true));
    assert_eq!(res_val.get("has_color_tag").and_then(Value::as_bool), Some(true));

    let runs = extract_rendered_text_runs(driver.clipped_shapes());
    assert!(runs.iter().any(|r| r.full_text == "2\u{2192}"), "multi-source badge `2→` must render alongside status badges");
    assert_clean_parity(&driver, "linked_sheets_pr4_status_badges_and_multisource_layout")?;
    Ok(())
}

#[test]
fn linked_sheets_pr4_keyboard_navigation_semantic_cursor_and_scope_controls() -> BoxRes {
    let app = build_parity_family_app()?;
    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);

    // 1. Focus `FamilyStrip` via `F6` from Navigator.
    driver.state_mut().app.nav.active_pane = ActiveWorkspacePane::Navigator;
    driver.run_settled();
    driver.press_egui_key(Key::F6, Modifiers::NONE);
    assert_eq!(driver.state().app.nav.active_pane, ActiveWorkspacePane::FamilyStrip, "F6 from Navigator must focus FamilyStrip");
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("data-1")), "F6 must not change active sheet");
    // Expected Used by order when scoped on data-1: data-2 (Data) -> res-1, res-frozen (Results) -> graph-1 (Graphs) -> layout-1 (Layouts).
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::Row(SheetId::from("data-2"))));

    // 2. Arrow Down: opens `res-1` (`mode: "family"`). Scope controls (`ScopeTarget`, `UseCurrent`) NOW appear above the rows!
    driver.press_egui_key(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("res-1")));
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("data-1")));
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::Row(SheetId::from("res-1"))));
    assert!(driver.frame_meta().find_by_widget_id("family.scope.use_current").is_some(), "Use current sheet must appear once active != scope");

    // 3. Arrow Down AGAIN: semantic cursor MUST advance cleanly to `res-frozen` (NOT jump backwards due to inserted scope controls!).
    driver.press_egui_key(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("res-frozen")));
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::Row(SheetId::from("res-frozen"))));

    // 4. `Shift+Enter` MUST do nothing (dropped in §7).
    driver.press_egui_key(Key::Enter, Modifiers::SHIFT);
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("data-1")), "Shift+Enter must not re-scope");

    // 5. Arrow Up back into scope controls: `res-1` -> `data-2` -> `UseCurrent` (focus only!) -> `ScopeTarget` (focus only!).
    driver.press_egui_key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::Row(SheetId::from("res-1"))));
    driver.press_egui_key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::Row(SheetId::from("data-2"))));
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("data-2")));

    driver.press_egui_key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::UseCurrent));
    assert_eq!(
        driver.state().app.document().active_sheet_id,
        Some(SheetId::from("data-2")),
        "landing on UseCurrent must focus only without changing sheet"
    );
    assert_eq!(
        driver.state().app.document().family_anchor_sheet_id,
        Some(SheetId::from("data-1")),
        "landing on UseCurrent must focus only without changing scope"
    );

    driver.press_egui_key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::ScopeTarget));
    assert_eq!(
        driver.state().app.document().active_sheet_id,
        Some(SheetId::from("data-2")),
        "landing on ScopeTarget must focus only without opening scoped sheet"
    );

    // 6. Press `Enter` on `ScopeTarget` -> returns to `data-1` (`mode: "family"`).
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("data-1")));
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("data-1")));
    assert!(driver.frame_meta().find_by_widget_id("family.scope.use_current").is_none());

    // 7. `Space` on `UseCurrent` switches scope to currently open sheet (`res-1`).
    driver.press_egui_key(Key::ArrowDown, Modifiers::NONE); // res-1
    driver.press_egui_key(Key::ArrowUp, Modifiers::NONE); // data-2
    driver.press_egui_key(Key::ArrowUp, Modifiers::NONE); // UseCurrent (active is data-2)
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::UseCurrent));
    let use_btn = driver.frame_meta().find_by_widget_id("family.scope.use_current").ok_or("missing use_current")?;
    assert_eq!(use_btn.role, "button", "Use current sheet must expose AccessKit button role");
    driver.press_egui_key(Key::Space, Modifiers::NONE);
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("data-2")));
    Ok(())
}

#[test]
fn linked_sheets_pr4_f2_rename_focus_return_and_shift_f10_context_menu() -> BoxRes {
    let app = build_parity_family_app()?;
    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);

    // 1. Focus `FamilyStrip` and move to `res-1`, collapse Results folder, press `F2` -> reveal & rename -> `Enter` returns focus to FamilyStrip.
    driver.state_mut().app.nav.active_pane = ActiveWorkspacePane::FamilyStrip;
    driver.run_settled();
    driver.press_egui_key(Key::ArrowDown, Modifiers::NONE); // res-1
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::Row(SheetId::from("res-1"))));
    driver.state_mut().app.nav.set_section_collapsed(SheetSection::Analyses, true);
    driver.run_settled();

    driver.press_egui_key(Key::F2, Modifiers::NONE);
    driver.run_settled();
    assert!(!driver.state().app.nav.is_section_collapsed(SheetSection::Analyses), "F2 must reveal sheet by expanding collapsed folder");
    assert!(driver.frame_meta().find_by_widget_id("nav.rename_input").is_some(), "F2 must start inline rename in Navigator");
    driver.state_mut().views.leading_dock.rename_draft = String::from("4PL Fit Renamed");
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    driver.run_settled();
    assert_eq!(
        driver.state().app.document().result_sheet(&SheetId::from("res-1")).map(|r| r.title().to_owned()),
        Some(String::from("4PL Fit Renamed"))
    );
    assert_eq!(driver.state().app.nav.active_pane, ActiveWorkspacePane::FamilyStrip, "Rename commit must return focus to FamilyStrip");
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::Row(SheetId::from("res-1"))));

    // 2. `F2` then `Escape` cancels rename and returns focus to FamilyStrip; `F2` on frozen sheet does nothing.
    driver.press_egui_key(Key::F2, Modifiers::NONE);
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("nav.rename_input").is_some());
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("nav.rename_input").is_none());
    assert_eq!(driver.state().app.nav.active_pane, ActiveWorkspacePane::FamilyStrip, "Rename cancel must return focus to FamilyStrip");

    driver.press_egui_key(Key::ArrowDown, Modifiers::NONE); // res-frozen
    assert_eq!(driver.state().views.leading_dock.family_focus_cursor, Some(FamilyFocusTarget::Row(SheetId::from("res-frozen"))));
    driver.press_egui_key(Key::F2, Modifiers::NONE);
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("nav.rename_input").is_none(), "F2 must not start rename on frozen sheet");

    // 3. `Shift+F10` in Linked sheets opens Linked sheets context menu WITHOUT activating menu bar.
    driver.press_egui_key(Key::F10, Modifiers::SHIFT);
    assert!(driver.frame_meta().find_by_widget_id("nav.ctx.show_links_here").is_some(), "Shift+F10 in FamilyStrip must open Linked sheets menu");
    assert!(!menu_file_has_focus(&driver), "Shift+F10 in FamilyStrip must not focus menu bar");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);

    // 4. `Shift+F10` in Navigator opens Navigator context menu WITHOUT activating menu bar.
    driver.state_mut().app.nav.active_pane = ActiveWorkspacePane::Navigator;
    driver.state_mut().views.leading_dock.focus_cursor = Some(NavigatorTreeNode::Sheet(SheetId::from("data-1")));
    driver.run_settled();
    driver.press_egui_key(Key::F10, Modifiers::SHIFT);
    assert!(driver.frame_meta().find_by_widget_id("nav.ctx.rename").is_some(), "Shift+F10 in Navigator must open Navigator context menu");
    assert!(
        driver.frame_meta().find_by_widget_id("nav.ctx.show_links_here").is_none(),
        "Navigator Shift+F10 menu must not include Linked sheets header items"
    );
    assert!(!menu_file_has_focus(&driver), "Navigator Shift+F10 must not focus menu bar");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);

    // 5. Bare `F10` still focuses the menu bar.
    driver.press_egui_key(Key::F10, Modifiers::NONE);
    assert!(menu_file_has_focus(&driver), "Bare F10 must still focus menu bar");
    Ok(())
}

#[test]
fn navigator_reveals_and_highlights_below_the_fold_open_result_and_auto_expands_collapsed_results() -> BoxRes {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, DescriptiveSpec, ResultSheet};

    fn shape_has_fill_in_rect(shape: &Shape, target: Rect, color: egui::Color32) -> bool {
        match shape {
            Shape::Rect(r) => r.fill == color && r.rect.intersect(target).area() > 16.0,
            Shape::Vec(children) => children.iter().any(|c| shape_has_fill_in_rect(c, target, color)),
            _ => false,
        }
    }

    let mut doc = ProjectDocument::new("TallNavigatorResultReveal")?;
    for i in 0..12 {
        let t = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
        doc.data_sheets.push(DataSheet::new(SheetId::new(format!("data-{i}")), format!("Dataset {i}"), TableArchetype::Column(t))?);
    }
    for i in 0..8 {
        let mut rs = ResultSheet::new(AnalysisSpec::new(format!("res-{i}"), "data-0", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
        rs.analysis.custom_title = Some(format!("Descriptive Result {i}"));
        doc.result_sheets.push(rs);
    }
    doc.active_sheet_id = Some(SheetId::from("res-7"));
    doc.family_anchor_sheet_id = Some(SheetId::from("res-7"));

    // 1. Initial open with below-the-fold Result active while Results folder is collapsed:
    //    Navigator must auto-expand Results, retry scroll until fully inside the clip rect,
    //    paint primary selection highlight, and render Linked sheets cleanly below the divider.
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = false;
    app.family_open = true;
    app.nav.set_section_collapsed(SheetSection::Analyses, true);
    app.sync_views();

    let mut driver = ShellFixture::driver_at(app, 1440.0, 720.0);
    assert!(
        !driver.state().app.nav.is_section_collapsed(SheetSection::Analyses),
        "opening with an active Result sheet must auto-expand a collapsed Results folder"
    );
    assert_eq!(driver.state().views.leading_dock.scroll_to_sheet, None, "scroll_to_sheet must clear once target row is in view");

    let nav_rect = driver.frame_meta().find_by_widget_id("nav.panel_header").ok_or("missing nav.panel_header")?.clipped_rect;
    let fam_hdr = driver.frame_meta().find_by_widget_id("family.header.toggle").ok_or("missing family.header.toggle")?.clone();
    assert!(fam_hdr.label.starts_with("Linked sheets"), "bottom pane header must render `Linked sheets`, not legacy `Family`: `{}`", fam_hdr.label);
    assert!(fam_hdr.clipped_rect.top() > nav_rect.bottom() + 100.0, "Linked sheets pane must sit cleanly at the bottom of the dock");

    let row_7 =
        driver.frame_meta().find_by_widget_id("nav.sheet.res-7").ok_or("active Result row nav.sheet.res-7 must be scrolled into view")?.clone();
    assert!(
        row_7.clipped_rect.top() >= nav_rect.bottom() - 1.0 && row_7.clipped_rect.bottom() <= fam_hdr.clipped_rect.top() + 1.0,
        "nav.sheet.res-7 ({:?}) must sit fully inside the Navigator scroll viewport [top={}, bottom={}]",
        row_7.clipped_rect,
        nav_rect.bottom(),
        fam_hdr.clipped_rect.top()
    );
    assert!(
        row_7.clipped_rect.height() >= 25.0,
        "nav.sheet.res-7 must be fully visible, not half-clipped (height={:.1})",
        row_7.clipped_rect.height()
    );
    assert_eq!(row_7.value.as_ref().and_then(|v| v.get("active")).and_then(serde_json::Value::as_bool), Some(true));
    assert_eq!(row_7.value.as_ref().and_then(|v| v.get("selected")).and_then(serde_json::Value::as_bool), Some(true));

    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let has_active_bg = driver.clipped_shapes().iter().any(|cs| shape_has_fill_in_rect(&cs.shape, row_7.clipped_rect, tokens.active_bg));
    assert!(has_active_bg, "active Result row must paint primary active_bg highlight");
    let ak_tree = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
    let ak_row_7 = ak_tree.nodes.iter().find(|(id, _)| *id == row_7.accesskit_id).map(|(_, n)| n).ok_or("missing AccessKit node for res-7")?;
    assert_eq!(ak_row_7.role(), egui::accesskit::Role::TreeItem);
    assert_eq!(ak_row_7.is_selected(), Some(true), "active Result row must expose AccessKit selected=true");

    // 2. Switch back to top Data sheet, collapse Results again, then select another below-the-fold
    //    Result (`res-6`): folder must re-expand and scroll `res-6` fully into view.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "data-0", "mode": "navigator" }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    driver.state_mut().app.nav.set_section_collapsed(SheetSection::Analyses, true);
    driver.run_settled();
    assert!(driver.state().app.nav.is_section_collapsed(SheetSection::Analyses));

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "res-6", "mode": "navigator" }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    assert!(!driver.state().app.nav.is_section_collapsed(SheetSection::Analyses), "selecting a Result must auto-expand collapsed Results folder");
    let row_6 = driver.frame_meta().find_by_widget_id("nav.sheet.res-6").ok_or("nav.sheet.res-6 must be scrolled into view")?.clone();
    assert!(
        row_6.clipped_rect.height() >= 25.0 && row_6.clipped_rect.bottom() <= fam_hdr.clipped_rect.top() + 1.0,
        "nav.sheet.res-6 ({:?}) must be fully visible above Linked sheets header ({:.1})",
        row_6.clipped_rect,
        fam_hdr.clipped_rect.top()
    );
    assert_eq!(row_6.value.as_ref().and_then(|v| v.get("active")).and_then(serde_json::Value::as_bool), Some(true));
    assert_eq!(driver.state().views.leading_dock.scroll_to_sheet, None);

    // 3. Guarded reveal when hidden by active kind filter or search query: `scroll_to_sheet` clears
    //    without staying stuck or fighting a collapsed Results folder.
    driver.state_mut().views.leading_dock.kind_chip = curvebook_ui_egui::egui_shell::leading_dock::NavigatorKindChip::Data;
    driver.state_mut().app.nav.set_section_collapsed(SheetSection::Analyses, true);
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "res-5", "mode": "navigator" }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    assert_eq!(driver.state().views.leading_dock.scroll_to_sheet, None, "kind-filtered target must clear scroll_to_sheet");
    assert!(driver.state().app.nav.is_section_collapsed(SheetSection::Analyses), "kind-filtered target must not force-expand hidden section");

    driver.state_mut().views.leading_dock.kind_chip = curvebook_ui_egui::egui_shell::leading_dock::NavigatorKindChip::All;
    driver.state_mut().app.nav.search_query = String::from("Dataset 5");
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "res-4", "mode": "navigator" }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    assert_eq!(driver.state().views.leading_dock.scroll_to_sheet, None, "search-filtered target must clear scroll_to_sheet");
    assert!(driver.state().app.nav.is_section_collapsed(SheetSection::Analyses), "search-filtered target must not force-expand hidden section");
    Ok(())
}
