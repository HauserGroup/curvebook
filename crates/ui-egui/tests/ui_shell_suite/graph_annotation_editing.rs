//! Integration tests for interactive move, resize, endpoint dragging, and inline
//! text editing of `GraphSheet` annotations (`Shape`, `LineOrArrow`, `TextBox`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_doc::AnnotationShapeKind;
use curvebook_ui_egui::PointerButton;
use curvebook_ui_egui::egui_shell::tokens::Tokens;
use egui::PointerButton as EguiPointerButton;

fn setup_graph_driver() -> Result<(EguiHumanPathDriver<'static, ShellTestState>, SheetId), String> {
    setup_graph_driver_with_theme(UiThemeMode::Light)
}

fn setup_graph_driver_with_theme(mode: UiThemeMode) -> Result<(EguiHumanPathDriver<'static, ShellTestState>, SheetId), String> {
    let (mut app, ds_id) = seed_xy_app(&[1.0, 2.0, 3.0, 4.0], &[10.0, 22.0, 31.0, 45.0]);
    app.set_theme_mode(mode);
    exec(&mut app, "graph.create", json!({ "sheet_id": "gs-ann", "data_sheet_id": ds_id.as_str(), "title": "XY Graph" }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "gs-ann" }))?;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.sync_views();
    let mut driver = make_commit_driver(app);
    driver.run_settled();
    Ok((driver, SheetId::new("gs-ann")))
}

fn annotation_at(driver: &EguiHumanPathDriver<'_, ShellTestState>, gs_id: &SheetId, idx: usize) -> Result<GraphAnnotation, String> {
    driver
        .state()
        .app
        .document()
        .graph_sheet(gs_id)
        .and_then(|g| g.spec.annotations.get(idx).cloned())
        .ok_or_else(|| format!("missing graph annotation at index {idx}"))
}

fn shape_bounds(
    driver: &EguiHumanPathDriver<'_, ShellTestState>,
    gs_id: &SheetId,
    idx: usize,
    expected_kind: AnnotationShapeKind,
) -> Result<RectPt, String> {
    match annotation_at(driver, gs_id, idx)? {
        GraphAnnotation::Shape { kind, bounds_pt, .. } => {
            ensure(kind == expected_kind, format!("expected shape {expected_kind:?}, got {kind:?}"))?;
            Ok(bounds_pt)
        }
        other => Err(format!("expected Shape at index {idx}, got {other:?}")),
    }
}

type LineEndpoints = ((f64, f64), (f64, f64));

fn line_endpoints(
    driver: &EguiHumanPathDriver<'_, ShellTestState>,
    gs_id: &SheetId,
    idx: usize,
    expected_arrowhead: bool,
) -> Result<LineEndpoints, String> {
    match annotation_at(driver, gs_id, idx)? {
        GraphAnnotation::LineOrArrow { start_pt, end_pt, arrowhead, .. } => {
            ensure(arrowhead == expected_arrowhead, format!("expected arrowhead={expected_arrowhead}, got {arrowhead}"))?;
            Ok((start_pt, end_pt))
        }
        other => Err(format!("expected LineOrArrow at index {idx}, got {other:?}")),
    }
}

fn textbox_markdown(driver: &EguiHumanPathDriver<'_, ShellTestState>, gs_id: &SheetId, idx: usize) -> Result<String, String> {
    match annotation_at(driver, gs_id, idx)? {
        GraphAnnotation::TextBox { markdown, .. } => Ok(markdown),
        other => Err(format!("expected TextBox at index {idx}, got {other:?}")),
    }
}

fn insert_draw_item(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, item_wid: &str) -> TestRes {
    driver.click_widget_id("toolbar.draw_shape.options")?;
    driver.click_widget_id(item_wid)?;
    ensure(driver.state().last_intent_error.is_none(), format!("intent error inserting `{item_wid}`: {:?}", driver.state().last_intent_error))
}

fn undo_and_settle(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) -> TestRes {
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    sync_app_to_driver(driver);
    Ok(())
}

fn redo_and_settle(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) -> TestRes {
    exec(&mut driver.state_mut().app, "edit.redo", json!({}))?;
    sync_app_to_driver(driver);
    Ok(())
}

#[test]
fn graph_draw_shapes_and_lines_drag_move_and_undo() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    // 1. Rectangle: insert via Draw dropdown, measure canvas scale (sx, sy), drag, verify delta + undo.
    insert_draw_item(&mut driver, "toolbar.draw_shape.rect")?;
    let rect_init = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;
    let rect_screen = widget_rect(&driver, "canvas.graph_ann.0")?;
    let sx = f64::from(rect_screen.width()) / rect_init.width;
    let sy = f64::from(rect_screen.height()) / rect_init.height;
    ensure(sx > 0.1 && sy > 0.1, format!("unexpected canvas scale sx={sx}, sy={sy}"))?;

    let rect_delta = Vec2::new(64.0, 44.0);
    let rect_from = widget_center(&driver, "canvas.graph_ann.0")?;
    driver.drag(rect_from, rect_from + rect_delta)?;
    ensure(driver.state().last_intent_error.is_none(), format!("rect drag error: {:?}", driver.state().last_intent_error))?;
    let rect_moved = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;
    assert_close_res(rect_moved.x - rect_init.x, f64::from(rect_delta.x) / sx, 0.35, "rect dx_pt")?;
    assert_close_res(rect_moved.y - rect_init.y, f64::from(rect_delta.y) / sy, 0.35, "rect dy_pt")?;
    assert_close_res(rect_moved.width, rect_init.width, 1e-6, "rect width preserved")?;
    assert_close_res(rect_moved.height, rect_init.height, 1e-6, "rect height preserved")?;

    undo_and_settle(&mut driver)?;
    let rect_undone = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;
    assert_close_res(rect_undone.x, rect_init.x, 1e-6, "rect undo x")?;
    assert_close_res(rect_undone.y, rect_init.y, 1e-6, "rect undo y")?;
    // Move Rectangle out of default (60, 60) slot so Ellipse does not overlap it.
    redo_and_settle(&mut driver)?;

    // 2. Ellipse: insert, drag, verify delta + preserved dimensions + undo.
    insert_draw_item(&mut driver, "toolbar.draw_shape.ellipse")?;
    let ell_init = shape_bounds(&driver, &gs_id, 1, AnnotationShapeKind::Ellipse)?;
    let ell_delta = Vec2::new(-30.0, 52.0);
    let ell_from = widget_center(&driver, "canvas.graph_ann.1")?;
    driver.drag(ell_from, ell_from + ell_delta)?;
    ensure(driver.state().last_intent_error.is_none(), format!("ellipse drag error: {:?}", driver.state().last_intent_error))?;
    let ell_moved = shape_bounds(&driver, &gs_id, 1, AnnotationShapeKind::Ellipse)?;
    assert_close_res(ell_moved.x - ell_init.x, f64::from(ell_delta.x) / sx, 0.35, "ellipse dx_pt")?;
    assert_close_res(ell_moved.y - ell_init.y, f64::from(ell_delta.y) / sy, 0.35, "ellipse dy_pt")?;
    assert_close_res(ell_moved.width, ell_init.width, 1e-6, "ellipse width preserved")?;
    assert_close_res(ell_moved.height, ell_init.height, 1e-6, "ellipse height preserved")?;

    undo_and_settle(&mut driver)?;
    let ell_undone = shape_bounds(&driver, &gs_id, 1, AnnotationShapeKind::Ellipse)?;
    assert_close_res(ell_undone.x, ell_init.x, 1e-6, "ellipse undo x")?;
    assert_close_res(ell_undone.y, ell_init.y, 1e-6, "ellipse undo y")?;

    // 3. Line (horizontal zero-height default): verify padded hit rect is clickable/draggable, verify both endpoints translate + undo.
    insert_draw_item(&mut driver, "toolbar.draw_shape.line")?;
    let (line_s0, line_e0) = line_endpoints(&driver, &gs_id, 2, false)?;
    assert_close_res(line_s0.1, line_e0.1, 1e-6, "default line must be horizontal (zero height)")?;
    let line_screen = widget_rect(&driver, "canvas.graph_ann.2")?;
    ensure(line_screen.height() >= 10.0, format!("horizontal line hit rect must be padded, got {line_screen:?}"))?;

    let line_delta = Vec2::new(48.0, 56.0);
    let line_from = line_screen.center();
    driver.drag(line_from, line_from + line_delta)?;
    ensure(driver.state().last_intent_error.is_none(), format!("line drag error: {:?}", driver.state().last_intent_error))?;
    let (line_s1, line_e1) = line_endpoints(&driver, &gs_id, 2, false)?;
    let exp_dx = f64::from(line_delta.x) / sx;
    let exp_dy = f64::from(line_delta.y) / sy;
    assert_close_res(line_s1.0 - line_s0.0, exp_dx, 0.35, "line start dx_pt")?;
    assert_close_res(line_s1.1 - line_s0.1, exp_dy, 0.35, "line start dy_pt")?;
    assert_close_res(line_e1.0 - line_e0.0, exp_dx, 0.35, "line end dx_pt")?;
    assert_close_res(line_e1.1 - line_e0.1, exp_dy, 0.35, "line end dy_pt")?;

    undo_and_settle(&mut driver)?;
    let (line_su, line_eu) = line_endpoints(&driver, &gs_id, 2, false)?;
    assert_close_res(line_su.0, line_s0.0, 1e-6, "line undo start_x")?;
    assert_close_res(line_su.1, line_s0.1, 1e-6, "line undo start_y")?;
    assert_close_res(line_eu.0, line_e0.0, 1e-6, "line undo end_x")?;
    assert_close_res(line_eu.1, line_e0.1, 1e-6, "line undo end_y")?;
    // Move Line out of default (40, 40)->(140, 40) slot so Arrow does not overlap it.
    redo_and_settle(&mut driver)?;

    // 4. Arrow (horizontal zero-height default): drag, verify both endpoints translate + undo.
    insert_draw_item(&mut driver, "toolbar.draw_shape.arrow")?;
    let (arr_s0, arr_e0) = line_endpoints(&driver, &gs_id, 3, true)?;
    assert_close_res(arr_s0.1, arr_e0.1, 1e-6, "default arrow must be horizontal (zero height)")?;
    let arr_screen = widget_rect(&driver, "canvas.graph_ann.3")?;
    ensure(arr_screen.height() >= 10.0, format!("horizontal arrow hit rect must be padded, got {arr_screen:?}"))?;

    let arr_delta = Vec2::new(36.0, 72.0);
    let arr_from = arr_screen.center();
    driver.drag(arr_from, arr_from + arr_delta)?;
    ensure(driver.state().last_intent_error.is_none(), format!("arrow drag error: {:?}", driver.state().last_intent_error))?;
    let (arr_s1, arr_e1) = line_endpoints(&driver, &gs_id, 3, true)?;
    let arr_dx = f64::from(arr_delta.x) / sx;
    let arr_dy = f64::from(arr_delta.y) / sy;
    assert_close_res(arr_s1.0 - arr_s0.0, arr_dx, 0.35, "arrow start dx_pt")?;
    assert_close_res(arr_s1.1 - arr_s0.1, arr_dy, 0.35, "arrow start dy_pt")?;
    assert_close_res(arr_e1.0 - arr_e0.0, arr_dx, 0.35, "arrow end dx_pt")?;
    assert_close_res(arr_e1.1 - arr_e0.1, arr_dy, 0.35, "arrow end dy_pt")?;

    undo_and_settle(&mut driver)?;
    let (arr_su, arr_eu) = line_endpoints(&driver, &gs_id, 3, true)?;
    assert_close_res(arr_su.0, arr_s0.0, 1e-6, "arrow undo start_x")?;
    assert_close_res(arr_su.1, arr_s0.1, 1e-6, "arrow undo start_y")?;
    assert_close_res(arr_eu.0, arr_e0.0, 1e-6, "arrow undo end_x")?;
    assert_close_res(arr_eu.1, arr_e0.1, 1e-6, "arrow undo end_y")?;
    Ok(())
}

#[test]
fn graph_shape_corner_resize_handle_grows_bounds_and_undoes() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    insert_draw_item(&mut driver, "toolbar.draw_shape.rect")?;
    let init = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;

    // Select the Rectangle to expose its 4 corner resize handles (no rotation handle).
    driver.click_widget_id("canvas.graph_ann.0")?;
    for wid in ["canvas.image.handle.nw", "canvas.image.handle.ne", "canvas.image.handle.sw", "canvas.image.handle.se"] {
        let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing shape handle `{wid}`"))?;
        ensure(entry.z_layer == ZLayer::FloatingOverlay, format!("handle `{wid}` must be FloatingOverlay, got {:?}", entry.z_layer))?;
    }
    ensure(!has_widget(&driver, "canvas.image.handle.rotate"), "Shape must not expose a rotation handle")?;

    // Drag the SE corner handle outward and verify width & height both grow while origin stays anchored.
    let se_pos = widget_center(&driver, "canvas.image.handle.se")?;
    driver.drag(se_pos, se_pos + Vec2::new(54.0, 36.0))?;
    ensure(driver.state().last_intent_error.is_none(), format!("shape SE resize error: {:?}", driver.state().last_intent_error))?;

    let resized = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;
    ensure(resized.width > init.width + 10.0, format!("expected width to grow from {}, got {}", init.width, resized.width))?;
    ensure(resized.height > init.height + 10.0, format!("expected height to grow from {}, got {}", init.height, resized.height))?;
    assert_close_res(resized.x, init.x, 0.25, "SE resize must keep x anchored")?;
    assert_close_res(resized.y, init.y, 0.25, "SE resize must keep y anchored")?;

    undo_and_settle(&mut driver)?;
    let undone = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;
    assert_close_res(undone.width, init.width, 1e-6, "shape resize undo width")?;
    assert_close_res(undone.height, init.height, 1e-6, "shape resize undo height")?;
    Ok(())
}

#[test]
fn graph_line_endpoint_handle_moves_end_while_fixing_start() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    insert_draw_item(&mut driver, "toolbar.draw_shape.arrow")?;
    let (init_start, init_end) = line_endpoints(&driver, &gs_id, 0, true)?;

    // Select the Arrow to expose endpoint handles.
    driver.click_widget_id("canvas.graph_ann.0")?;
    for wid in ["canvas.line.handle.start", "canvas.line.handle.end"] {
        let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing line handle `{wid}`"))?;
        ensure(entry.z_layer == ZLayer::FloatingOverlay, format!("handle `{wid}` must be FloatingOverlay, got {:?}", entry.z_layer))?;
    }

    // Drag the end handle vertically downward; end_pt.1 must increase while start_pt remains fixed.
    let end_pos = widget_center(&driver, "canvas.line.handle.end")?;
    driver.drag(end_pos, end_pos + Vec2::new(0.0, 64.0))?;
    ensure(driver.state().last_intent_error.is_none(), format!("line endpoint drag error: {:?}", driver.state().last_intent_error))?;

    let (after_start, after_end) = line_endpoints(&driver, &gs_id, 0, true)?;
    assert_close_res(after_start.0, init_start.0, 1e-6, "start_pt.x must remain fixed")?;
    assert_close_res(after_start.1, init_start.1, 1e-6, "start_pt.y must remain fixed")?;
    assert_close_res(after_end.0, init_end.0, 0.5, "vertical drag must keep end_pt.x near original")?;
    ensure(after_end.1 > init_end.1 + 15.0, format!("expected end_pt.y to move downward from {}, got {}", init_end.1, after_end.1))?;

    undo_and_settle(&mut driver)?;
    let (undone_start, undone_end) = line_endpoints(&driver, &gs_id, 0, true)?;
    assert_close_res(undone_start.0, init_start.0, 1e-6, "undo start_pt.x")?;
    assert_close_res(undone_start.1, init_start.1, 1e-6, "undo start_pt.y")?;
    assert_close_res(undone_end.0, init_end.0, 1e-6, "undo end_pt.x")?;
    assert_close_res(undone_end.1, init_end.1, 1e-6, "undo end_pt.y")?;
    Ok(())
}

#[test]
fn graph_textbox_double_click_inline_edit_commit_cancel_and_undo() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    // 1. Insert TextBox via toolbar.write_text_box and verify default markdown.
    driver.click_widget_id("toolbar.write_text_box")?;
    ensure(driver.state().last_intent_error.is_none(), format!("insert textbox error: {:?}", driver.state().last_intent_error))?;
    let orig_text = textbox_markdown(&driver, &gs_id, 0)?;
    ensure(orig_text == "Annotation", format!("expected default TextBox markdown `Annotation`, got `{orig_text}`"))?;

    // 2. Double-click canvas.graph_ann.0 -> inline editor appears at FloatingOverlay with role "textbox".
    dbl_click_widget(&mut driver, "canvas.graph_ann.0")?;
    let editor = driver
        .frame_meta()
        .find_by_widget_id("canvas.graph_ann.0.editor")
        .ok_or("expected inline editor `canvas.graph_ann.0.editor` after double-clicking TextBox")?;
    ensure(editor.role == "textbox", format!("expected editor role `textbox`, got `{}`", editor.role))?;
    ensure(editor.z_layer == ZLayer::FloatingOverlay, format!("expected editor FloatingOverlay, got {:?}", editor.z_layer))?;

    // 3. Edit text and press Enter to commit.
    replace_focused_text(&mut driver, "IC50 = 12.4 nM")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    driver.run_settled();
    ensure(driver.state().last_intent_error.is_none(), format!("textbox commit error: {:?}", driver.state().last_intent_error))?;
    ensure(!has_widget(&driver, "canvas.graph_ann.0.editor"), "inline editor must close after pressing Enter")?;
    let committed = textbox_markdown(&driver, &gs_id, 0)?;
    ensure(committed == "IC50 = 12.4 nM", format!("expected committed text `IC50 = 12.4 nM`, got `{committed}`"))?;

    // 4. Double-click again, type draft text, press Escape -> cancels without mutating.
    dbl_click_widget(&mut driver, "canvas.graph_ann.0")?;
    ensure(has_widget(&driver, "canvas.graph_ann.0.editor"), "expected inline editor to reopen on second double-click")?;
    replace_focused_text(&mut driver, "Discarded Draft")?;
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.run_settled();
    ensure(!has_widget(&driver, "canvas.graph_ann.0.editor"), "inline editor must close after pressing Escape")?;
    let after_escape = textbox_markdown(&driver, &gs_id, 0)?;
    ensure(after_escape == "IC50 = 12.4 nM", format!("Escape must cancel without mutating, got `{after_escape}`"))?;

    // 5. Undo restores the previous text (`Annotation`), confirming Escape did not push an undo entry.
    undo_and_settle(&mut driver)?;
    let undone = textbox_markdown(&driver, &gs_id, 0)?;
    ensure(undone == "Annotation", format!("expected undo to restore `Annotation`, got `{undone}`"))?;
    Ok(())
}

#[test]
fn diagonal_line_empty_bbox_corner_passes_through_while_segment_hits() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    // Place a Rectangle in the bottom-left corner (index 0) and a diagonal Arrow (index 1) whose
    // bounding box spans across the Rectangle while the segment itself passes far above-right of it.
    let annotations = vec![
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::Rectangle,
            bounds_pt: RectPt::new(40.0, 140.0, 36.0, 36.0),
            stroke_color: Rgba8 { r: 0x22, g: 0x44, b: 0x88, a: 0xff },
            stroke_width_pt: 1.5,
            dash: LineDashStyle::Solid,
            fill_color: None,
        },
        GraphAnnotation::LineOrArrow {
            start_pt: (40.0, 40.0),
            end_pt: (180.0, 180.0),
            arrowhead: true,
            dash: LineDashStyle::Solid,
            color: Rgba8 { r: 0x11, g: 0x11, b: 0x11, a: 0xff },
            width_pt: None,
        },
    ];
    exec(&mut driver.state_mut().app, "graph.setSpec", json!({ "sheet_id": gs_id.as_str(), "spec": { "annotations": annotations } }))?;
    sync_app_to_driver(&mut driver);

    let (diag_s0, diag_e0) = line_endpoints(&driver, &gs_id, 1, true)?;
    let line_bbox = widget_rect(&driver, "canvas.graph_ann.1")?;
    let rect_center = widget_center(&driver, "canvas.graph_ann.0")?;
    ensure(
        line_bbox.contains(rect_center),
        format!("test setup requires rect center {rect_center:?} to lie inside diagonal line bbox {line_bbox:?}"),
    )?;

    // Clicking the empty bottom-left corner of the diagonal line's bounding box must pass through to
    // the underlying Rectangle (index 0) instead of selecting the diagonal line (index 1).
    driver.click_at(rect_center)?;
    ensure(!has_widget(&driver, "canvas.line.handle.start"), "clicking an empty corner of a diagonal line's bounding box must not select the line")?;
    ensure(has_widget(&driver, "canvas.image.handle.se"), "clicking through a diagonal line's empty bbox corner must select the underlying shape")?;

    // Dragging starting in that empty corner must move the underlying shape, not the diagonal line.
    driver.drag(rect_center, rect_center + Vec2::new(20.0, -16.0))?;
    let (after_corner_s, after_corner_e) = line_endpoints(&driver, &gs_id, 1, true)?;
    assert_close_res(after_corner_s.0, diag_s0.0, 1e-6, "empty corner drag must not move start_pt.x")?;
    assert_close_res(after_corner_s.1, diag_s0.1, 1e-6, "empty corner drag must not move start_pt.y")?;
    assert_close_res(after_corner_e.0, diag_e0.0, 1e-6, "empty corner drag must not move end_pt.x")?;
    assert_close_res(after_corner_e.1, diag_e0.1, 1e-6, "empty corner drag must not move end_pt.y")?;

    // Clicking on the diagonal segment midpoint MUST select the line, and dragging from it MUST move both endpoints.
    let seg_mid = line_bbox.center();
    driver.click_at(seg_mid)?;
    ensure(has_widget(&driver, "canvas.line.handle.start"), "clicking on the diagonal line segment must select the line")?;
    driver.drag(seg_mid, seg_mid + Vec2::new(32.0, 20.0))?;
    ensure(driver.state().last_intent_error.is_none(), format!("diagonal segment drag error: {:?}", driver.state().last_intent_error))?;
    let (moved_s, moved_e) = line_endpoints(&driver, &gs_id, 1, true)?;
    ensure(moved_s.0 > diag_s0.0 + 5.0 && moved_e.0 > diag_e0.0 + 5.0, format!("expected diagonal drag to translate x: {moved_s:?}, {moved_e:?}"))?;
    ensure(moved_s.1 > diag_s0.1 + 3.0 && moved_e.1 > diag_e0.1 + 3.0, format!("expected diagonal drag to translate y: {moved_s:?}, {moved_e:?}"))?;
    Ok(())
}

#[test]
fn textbox_focus_loss_commit_preserves_same_frame_toolbar_insert() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    // 1. Insert first TextBox and enter inline edit mode.
    driver.click_widget_id("toolbar.write_text_box")?;
    dbl_click_widget(&mut driver, "canvas.graph_ann.0")?;
    ensure(has_widget(&driver, "canvas.graph_ann.0.editor"), "expected inline editor to open")?;

    // 2. Edit the draft text, then click `toolbar.write_text_box` directly without pressing Enter.
    // Focus-loss commit must prepend its `graph.setSpec` before the toolbar's `graph.addAnnotation`
    // so both the edited markdown AND the newly inserted TextBox survive.
    replace_focused_text(&mut driver, "Edited Before Insert")?;
    driver.click_widget_id("toolbar.write_text_box")?;
    ensure(driver.state().last_intent_error.is_none(), format!("focus-loss + toolbar insert error: {:?}", driver.state().last_intent_error))?;
    ensure(!has_widget(&driver, "canvas.graph_ann.0.editor"), "inline editor must close on focus loss")?;

    let ann_count = driver.state().app.document().graph_sheet(&gs_id).map_or(0, |g| g.spec.annotations.len());
    ensure(ann_count == 2, format!("expected 2 annotations after focus-loss commit + toolbar insert, got {ann_count}"))?;
    let first_md = textbox_markdown(&driver, &gs_id, 0)?;
    let second_md = textbox_markdown(&driver, &gs_id, 1)?;
    ensure(first_md == "Edited Before Insert", format!("expected first TextBox edit to survive, got `{first_md}`"))?;
    ensure(second_md == "Annotation", format!("expected newly inserted TextBox to survive, got `{second_md}`"))?;
    Ok(())
}

fn model_equation_bounds(driver: &EguiHumanPathDriver<'_, ShellTestState>, gs_id: &SheetId, idx: usize) -> Result<RectPt, String> {
    match annotation_at(driver, gs_id, idx)? {
        GraphAnnotation::ModelEquation { bounds_pt, .. } => Ok(bounds_pt),
        other => Err(format!("expected ModelEquation at index {idx}, got {other:?}")),
    }
}

#[test]
fn graph_model_equation_drag_move_and_undo() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;
    let ds_id = driver.state().app.document().data_sheets.first().map(|d| d.id.clone()).ok_or("missing seeded data sheet")?;
    exec(
        &mut driver.state_mut().app,
        "analysis.run",
        json!({ "sheet_id": "rs-lin", "source_sheet_id": ds_id.as_str(), "kind": "linear_regression" }),
    )?;
    exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": gs_id.as_str() }))?;

    let init_bounds = RectPt::new(40.0, 40.0, 0.0, 0.0);
    let annotations = vec![GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("rs-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: init_bounds,
        font_size_pt: 10.0,
        bordered: true,
    }];
    exec(&mut driver.state_mut().app, "graph.setSpec", json!({ "sheet_id": gs_id.as_str(), "spec": { "annotations": annotations } }))?;
    sync_app_to_driver(&mut driver);

    let entry = driver.frame_meta().find_by_widget_id("canvas.graph_ann.0").ok_or("missing ModelEquation overlay `canvas.graph_ann.0`")?;
    ensure(entry.label == "Model Equation", format!("expected label `Model Equation`, got `{}`", entry.label))?;
    let eq_screen = widget_rect(&driver, "canvas.graph_ann.0")?;
    ensure(eq_screen.width() > 20.0 && eq_screen.height() > 8.0, format!("expected fallback hit rect, got {eq_screen:?}"))?;

    let from = eq_screen.center();
    driver.drag(from, from + Vec2::new(50.0, 36.0))?;
    ensure(driver.state().last_intent_error.is_none(), format!("model equation drag error: {:?}", driver.state().last_intent_error))?;

    let moved = model_equation_bounds(&driver, &gs_id, 0)?;
    ensure(moved.x > init_bounds.x + 5.0, format!("expected ModelEquation x to increase from {}, got {}", init_bounds.x, moved.x))?;
    ensure(moved.y > init_bounds.y + 5.0, format!("expected ModelEquation y to increase from {}, got {}", init_bounds.y, moved.y))?;
    assert_close_res(moved.width, 0.0, 1e-6, "auto-sized ModelEquation width preserved")?;
    assert_close_res(moved.height, 0.0, 1e-6, "auto-sized ModelEquation height preserved")?;

    undo_and_settle(&mut driver)?;
    let undone = model_equation_bounds(&driver, &gs_id, 0)?;
    assert_close_res(undone.x, init_bounds.x, 1e-6, "ModelEquation undo x")?;
    assert_close_res(undone.y, init_bounds.y, 1e-6, "ModelEquation undo y")?;
    Ok(())
}

#[test]
fn graph_annotation_delete_shortcut_and_textbox_backspace_guard() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    // Insert a Rectangle (index 0), select it, verify Delete is ignored when another workspace pane has focus.
    insert_draw_item(&mut driver, "toolbar.draw_shape.rect")?;
    driver.click_widget_id("canvas.graph_ann.0")?;
    ensure(has_widget(&driver, "canvas.image.handle.se"), "expected Rectangle to be selected")?;
    driver.state_mut().app.nav.active_pane = ActiveWorkspacePane::Navigator;
    driver.press_egui_key(Key::Delete, Modifiers::NONE);
    driver.run_settled();
    let count_unfocused = driver.state().app.document().graph_sheet(&gs_id).map_or(0, |g| g.spec.annotations.len());
    ensure(count_unfocused == 1, format!("Delete while Navigator is focused must not remove annotation, got {count_unfocused}"))?;

    // Return focus to MainCanvasOrGrid and press Delete -> removes it.
    driver.state_mut().app.nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;
    driver.press_egui_key(Key::Delete, Modifiers::NONE);
    driver.run_settled();
    ensure(driver.state().last_intent_error.is_none(), format!("delete shortcut error: {:?}", driver.state().last_intent_error))?;
    let after_del = driver.state().app.document().graph_sheet(&gs_id).map_or(0, |g| g.spec.annotations.len());
    ensure(after_del == 0, format!("expected 0 annotations after Delete, got {after_del}"))?;
    ensure(!has_widget(&driver, "canvas.image.handle.se"), "selection handles must clear after Delete")?;

    // Undo restores the Rectangle.
    undo_and_settle(&mut driver)?;
    let after_undo = driver.state().app.document().graph_sheet(&gs_id).map_or(0, |g| g.spec.annotations.len());
    ensure(after_undo == 1, format!("expected 1 annotation after undo, got {after_undo}"))?;

    // Insert a TextBox (index 1) and double-click it to enter inline edit mode;
    // pressing Backspace must edit the text and NOT delete the annotation.
    driver.click_widget_id("toolbar.write_text_box")?;
    dbl_click_widget(&mut driver, "canvas.graph_ann.1")?;
    ensure(has_widget(&driver, "canvas.graph_ann.1.editor"), "expected TextBox inline editor to open")?;
    driver.press_egui_key(Key::Backspace, Modifiers::NONE);
    driver.run_settled();
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    driver.run_settled();
    let count_after_bs = driver.state().app.document().graph_sheet(&gs_id).map_or(0, |g| g.spec.annotations.len());
    ensure(count_after_bs == 2, format!("Backspace while inline-editing TextBox must not delete annotation, got {count_after_bs}"))?;
    let edited_md = textbox_markdown(&driver, &gs_id, 1)?;
    ensure(edited_md == "Annotatio", format!("expected Backspace to trim last char (`Annotatio`), got `{edited_md}`"))?;
    Ok(())
}

#[test]
fn graph_annotation_context_menu_remove_annotation() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    insert_draw_item(&mut driver, "toolbar.draw_shape.rect")?;
    let pos = widget_center(&driver, "canvas.graph_ann.0")?;
    driver.click_at_button(pos, PointerButton::Secondary, KeyModifiers::default())?;
    ensure(has_widget(&driver, "canvas.graph_ctx.remove_annotation"), "expected `canvas.graph_ctx.remove_annotation` in annotation context menu")?;

    driver.click_widget_id("canvas.graph_ctx.remove_annotation")?;
    ensure(driver.state().last_intent_error.is_none(), format!("context menu remove error: {:?}", driver.state().last_intent_error))?;
    let count_after = driver.state().app.document().graph_sheet(&gs_id).map_or(0, |g| g.spec.annotations.len());
    ensure(count_after == 0, format!("expected 0 annotations after context menu remove, got {count_after}"))?;
    ensure(driver.state().views.canvas_view.selected_graph_annotation.is_none(), "selection must clear after context menu remove")?;

    undo_and_settle(&mut driver)?;
    let count_undone = driver.state().app.document().graph_sheet(&gs_id).map_or(0, |g| g.spec.annotations.len());
    ensure(count_undone == 1, format!("expected undo to restore removed annotation, got {count_undone}"))?;
    Ok(())
}

#[test]
fn graph_annotation_empty_canvas_click_deselects_but_handle_click_preserves() -> TestRes {
    let (mut driver, _gs_id) = setup_graph_driver()?;

    insert_draw_item(&mut driver, "toolbar.draw_shape.rect")?;
    driver.click_widget_id("canvas.graph_ann.0")?;
    ensure(driver.state().views.canvas_view.selected_graph_annotation == Some(0), "expected Rectangle to be selected")?;
    ensure(has_widget(&driver, "canvas.image.handle.se"), "expected SE handle when selected")?;

    // Clicking a resize handle without dragging must keep the annotation selected.
    let se_pos = widget_center(&driver, "canvas.image.handle.se")?;
    driver.click_at(se_pos)?;
    ensure(driver.state().views.canvas_view.selected_graph_annotation == Some(0), "clicking a resize handle must not deselect the annotation")?;
    ensure(has_widget(&driver, "canvas.image.handle.se"), "SE handle must remain visible after handle click")?;

    // Clicking empty canvas outside the annotation clears selection.
    let rect_screen = widget_rect(&driver, "canvas.graph_ann.0")?;
    let empty_pos = rect_screen.right_bottom() + Vec2::new(90.0, 90.0);
    driver.click_at(empty_pos)?;
    ensure(driver.state().views.canvas_view.selected_graph_annotation.is_none(), "clicking empty canvas must clear selected_graph_annotation")?;
    ensure(!has_widget(&driver, "canvas.image.handle.se"), "handles must disappear after empty canvas click")?;
    Ok(())
}

#[test]
fn graph_textbox_inline_editor_uses_matching_input_tokens_in_dark_and_high_contrast() -> TestRes {
    for mode in [UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let (mut driver, gs_id) = setup_graph_driver_with_theme(mode)?;
        let tokens = Tokens::for_mode(mode);

        driver.click_widget_id("toolbar.write_text_box")?;
        dbl_click_widget(&mut driver, "canvas.graph_ann.0")?;
        let editor_rect = widget_rect(&driver, "canvas.graph_ann.0.editor")?;

        let mut found_input_bg = false;
        let mut found_paper_white_bg = false;
        let mut found_contrasting_text = false;
        let mut visit_shape = |shape: &Shape| match shape {
            Shape::Rect(r)
                if r.rect.intersects(editor_rect)
                    && (r.rect.width() - editor_rect.width()).abs() <= 20.0
                    && (r.rect.height() - editor_rect.height()).abs() <= 20.0 =>
            {
                if r.fill == tokens.input_bg {
                    found_input_bg = true;
                }
                if r.fill == tokens.paper_white && tokens.paper_white != tokens.input_bg {
                    found_paper_white_bg = true;
                }
            }
            Shape::Text(t) if editor_rect.contains(t.pos) || t.visual_bounding_rect().intersects(editor_rect) => {
                let text_col = t.override_text_color.or_else(|| t.galley.job.sections.first().map(|s| s.format.color));
                if text_col == Some(tokens.text_primary) && tokens.text_primary != tokens.input_bg {
                    found_contrasting_text = true;
                }
            }
            _ => {}
        };
        for clipped in driver.clipped_shapes() {
            if let Shape::Vec(children) = &clipped.shape {
                for child in children {
                    visit_shape(child);
                }
            } else {
                visit_shape(&clipped.shape);
            }
        }
        ensure(found_input_bg, format!("{mode:?}: inline editor must paint tokens.input_bg behind TextEdit"))?;
        ensure(!found_paper_white_bg, format!("{mode:?}: inline editor must not paint tokens.paper_white in dark/high-contrast theme"))?;
        ensure(found_contrasting_text, format!("{mode:?}: inline editor text must use tokens.text_primary contrasting with tokens.input_bg"))?;

        replace_focused_text(&mut driver, "Theme Checked")?;
        driver.press_egui_key(Key::Enter, Modifiers::NONE);
        driver.run_settled();
        let committed = textbox_markdown(&driver, &gs_id, 0)?;
        ensure(committed == "Theme Checked", format!("{mode:?}: expected committed text `Theme Checked`, got `{committed}`"))?;
    }
    Ok(())
}

#[test]
fn middle_button_drag_does_not_move_graph_annotation() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;

    insert_draw_item(&mut driver, "toolbar.draw_shape.rect")?;
    let init_bounds = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;
    let from = widget_center(&driver, "canvas.graph_ann.0")?;
    let mid = from + Vec2::new(35.0, 25.0);
    let to = from + Vec2::new(70.0, 50.0);

    driver.dispatch_events(vec![Event::PointerMoved(from)]);
    driver.dispatch_events(vec![Event::PointerButton { pos: from, button: EguiPointerButton::Middle, pressed: true, modifiers: Modifiers::NONE }]);
    driver.dispatch_events(vec![Event::PointerMoved(mid)]);
    ensure(driver.state().views.canvas_view.image_gesture.is_none(), "middle-button drag must not start an annotation move gesture")?;
    let mid_bounds = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;
    ensure(mid_bounds == init_bounds, format!("middle-button drag must not commit a move mid-drag: {mid_bounds:?} != {init_bounds:?}"))?;

    driver.dispatch_events(vec![Event::PointerMoved(to)]);
    driver.dispatch_events(vec![Event::PointerButton { pos: to, button: EguiPointerButton::Middle, pressed: false, modifiers: Modifiers::NONE }]);
    driver.run_settled();
    let final_bounds = shape_bounds(&driver, &gs_id, 0, AnnotationShapeKind::Rectangle)?;
    ensure(final_bounds == init_bounds, format!("middle-button drag must not move annotation on release: {final_bounds:?} != {init_bounds:?}"))?;
    Ok(())
}

fn textbox_bounds(driver: &EguiHumanPathDriver<'_, ShellTestState>, gs_id: &SheetId, idx: usize) -> Result<RectPt, String> {
    match annotation_at(driver, gs_id, idx)? {
        GraphAnnotation::TextBox { bounds_pt, .. } => Ok(bounds_pt),
        other => Err(format!("expected TextBox at index {idx}, got {other:?}")),
    }
}

#[test]
fn dragging_point_anchored_textbox_preserves_auto_size_bounds() -> TestRes {
    let (mut driver, gs_id) = setup_graph_driver()?;
    let annots = vec![
        GraphAnnotation::TextBox { bounds_pt: RectPt::new(80.0, 60.0, 0.0, 0.0), markdown: String::from("Point Anchored"), bordered: true },
        GraphAnnotation::TextBox { bounds_pt: RectPt::new(220.0, 140.0, 95.0, 32.0), markdown: String::from("Explicit Box"), bordered: true },
    ];
    exec(&mut driver.state_mut().app, "graph.setSpec", json!({ "sheet_id": gs_id.as_str(), "spec": { "annotations": annots } }))?;
    sync_app_to_driver(&mut driver);

    // Drag point-anchored (0.0, 0.0) TextBox: x/y must move while width/height remain 0.0 (not 120x24 fallback).
    let pt_from = widget_center(&driver, "canvas.graph_ann.0")?;
    driver.drag(pt_from, pt_from + Vec2::new(40.0, 30.0))?;
    ensure(driver.state().last_intent_error.is_none(), format!("textbox drag error: {:?}", driver.state().last_intent_error))?;
    let moved_pt = textbox_bounds(&driver, &gs_id, 0)?;
    ensure(moved_pt.x > 85.0 && moved_pt.y > 65.0, format!("point-anchored textbox should move: {moved_pt:?}"))?;
    assert_close_res(moved_pt.width, 0.0, 1e-6, "point-anchored width must stay 0.0")?;
    assert_close_res(moved_pt.height, 0.0, 1e-6, "point-anchored height must stay 0.0")?;

    // Drag explicit-size TextBox: x/y must move while explicit (95, 32) dimensions remain intact.
    let box_from = widget_center(&driver, "canvas.graph_ann.1")?;
    driver.drag(box_from, box_from + Vec2::new(28.0, 20.0))?;
    ensure(driver.state().last_intent_error.is_none(), format!("explicit textbox drag error: {:?}", driver.state().last_intent_error))?;
    let moved_box = textbox_bounds(&driver, &gs_id, 1)?;
    ensure(moved_box.x > 225.0 && moved_box.y > 145.0, format!("explicit textbox should move: {moved_box:?}"))?;
    assert_close_res(moved_box.width, 95.0, 1e-6, "explicit width preserved")?;
    assert_close_res(moved_box.height, 32.0, 1e-6, "explicit height preserved")?;
    Ok(())
}

#[test]
fn inspector_annotation_removal_reconciles_selection_editor_and_split_panes() -> TestRes {
    use curvebook_ui_egui::egui_shell::canvas_view::{
        CanvasPerSheetViewportState, CanvasViewEguiState, ImageGestureKind, ImageTransformGestureState, InlineTextBoxEditState,
    };
    use curvebook_ui_egui::egui_shell::{PendingUiIntents, UiIntent};

    let (mut driver, gs_id) = setup_graph_driver()?;
    let annots = vec![
        GraphAnnotation::TextBox { bounds_pt: RectPt::new(60.0, 50.0, 80.0, 24.0), markdown: String::from("Alpha"), bordered: false },
        GraphAnnotation::TextBox { bounds_pt: RectPt::new(160.0, 50.0, 80.0, 24.0), markdown: String::from("Beta"), bordered: false },
        GraphAnnotation::TextBox { bounds_pt: RectPt::new(260.0, 50.0, 80.0, 24.0), markdown: String::from("Gamma"), bordered: false },
    ];
    exec(&mut driver.state_mut().app, "graph.setSpec", json!({ "sheet_id": gs_id.as_str(), "spec": { "annotations": annots } }))?;
    driver.state_mut().app.egui_views.trailing_collapsed_rail = false;
    driver.state_mut().views.trailing_collapsed_rail = false;
    sync_app_to_driver(&mut driver);

    driver.click_widget_id("inspector.graph.tab.annotations")?;

    // Select annotation 2 ("Gamma") in primary + secondary split panes and mark it as being edited in secondary.
    {
        let st = driver.state_mut();
        st.views.canvas_view.selected_graph_annotation = Some(2);
        st.app.egui_views.canvas_view.selected_graph_annotation = Some(2);
        let sec = &mut st.app.egui_views.center_stage.secondary_canvas_view;
        sec.active_viewport_sheet = Some(gs_id.clone());
        sec.selected_graph_annotation = Some(2);
        sec.sheet_viewports.insert(gs_id.clone(), CanvasPerSheetViewportState { selected_graph_annotation: Some(2), ..Default::default() });
        sec.editing_textbox = Some(InlineTextBoxEditState {
            sheet_id: gs_id.clone(),
            annotation_index: 2,
            original_markdown: String::from("Gamma"),
            draft_markdown: String::from("Gamma draft"),
            needs_focus: false,
        });
        st.views.center_stage.secondary_canvas_view = sec.clone();
    }
    driver.run_settled();

    // Remove annotation 0 ("Alpha") from Inspector -> index 2 must remap to 1 in both panes.
    driver.click_widget_id("inspector.graph.annot.remove.0")?;
    ensure(driver.state().last_intent_error.is_none(), format!("remove.0 error: {:?}", driver.state().last_intent_error))?;
    ensure(textbox_markdown(&driver, &gs_id, 0)? == "Beta", "index 0 should now be Beta")?;
    ensure(textbox_markdown(&driver, &gs_id, 1)? == "Gamma", "index 1 should now be Gamma")?;
    ensure(
        driver.state().app.egui_views.canvas_view.selected_graph_annotation == Some(1),
        format!("primary selection should remap 2 -> 1, got {:?}", driver.state().app.egui_views.canvas_view.selected_graph_annotation),
    )?;
    let sec_after_0 = &driver.state().app.egui_views.center_stage.secondary_canvas_view;
    ensure(
        sec_after_0.selected_graph_annotation == Some(1),
        format!("secondary selection should remap 2 -> 1, got {:?}", sec_after_0.selected_graph_annotation),
    )?;
    ensure(
        sec_after_0.editing_textbox.as_ref().map(|e| e.annotation_index) == Some(1),
        format!("secondary editing_textbox should remap 2 -> 1, got {:?}", sec_after_0.editing_textbox),
    )?;

    // Remove annotation 1 ("Gamma", currently selected & edited) -> selection and editor must clear in both panes.
    driver.click_widget_id("inspector.graph.annot.remove.1")?;
    ensure(driver.state().app.egui_views.canvas_view.selected_graph_annotation.is_none(), "primary selection must clear when removed")?;
    let sec_after_1 = &driver.state().app.egui_views.center_stage.secondary_canvas_view;
    ensure(sec_after_1.selected_graph_annotation.is_none(), "secondary selection must clear when removed")?;
    ensure(sec_after_1.editing_textbox.is_none(), "secondary editing_textbox must clear when removed")?;

    // Out-of-range RemoveGraphAnnotation and sizing-pass deferral must leave canvas selection untouched.
    driver.state_mut().app.egui_views.canvas_view.selected_graph_annotation = Some(0);
    let mut bad_intents = PendingUiIntents::new();
    bad_intents.push(UiIntent::RemoveGraphAnnotation { sheet_id: gs_id.clone(), removed_idx: 99 });
    let batch = bad_intents.commit_all_if_settled(&mut driver.state_mut().app, false);
    ensure(batch.first_error().is_some(), "out-of-range annotation removal must return an error")?;
    ensure(
        driver.state().app.egui_views.canvas_view.selected_graph_annotation == Some(0),
        "failed annotation removal must preserve selected_graph_annotation",
    )?;
    let mut sizing_intents = PendingUiIntents::new();
    sizing_intents.push(UiIntent::RemoveGraphAnnotation { sheet_id: gs_id.clone(), removed_idx: 0 });
    let sizing_batch = sizing_intents.commit_all_if_settled(&mut driver.state_mut().app, true);
    ensure(sizing_batch.first_error().is_none(), "sizing-pass deferral must not error")?;
    ensure(
        driver.state().app.egui_views.canvas_view.selected_graph_annotation == Some(0),
        "sizing-pass deferral must not mutate selected_graph_annotation",
    )?;
    ensure(textbox_markdown(&driver, &gs_id, 0)? == "Beta", "sizing-pass deferral must not remove annotation")?;

    // Verify off-sheet viewport map and non-layout image_gesture reconciliation directly on CanvasViewEguiState.
    let other_id = SheetId::new("gs-other");
    let mut cv = CanvasViewEguiState { active_viewport_sheet: Some(other_id), selected_graph_annotation: Some(0), ..Default::default() };
    cv.sheet_viewports.insert(gs_id.clone(), CanvasPerSheetViewportState { selected_graph_annotation: Some(2), ..Default::default() });
    cv.image_gesture = Some(ImageTransformGestureState {
        sheet_id: gs_id.clone(),
        is_layout: false,
        target_index: 2,
        kind: ImageGestureKind::Move,
        start_scene_pt: [0.0, 0.0],
        start_screen_pt: [0.0, 0.0],
        initial_bounds_pt: RectPt::new(0.0, 0.0, 10.0, 10.0),
        current_bounds_pt: RectPt::new(0.0, 0.0, 10.0, 10.0),
        initial_rotation_deg: 0.0,
        current_rotation_deg: 0.0,
        initial_lock_aspect: true,
        shift_unlocked: false,
        cmd_held_at_start: false,
        duplicate_on_commit: false,
        initial_line_pts: None,
        current_line_pts: None,
    });
    cv.on_graph_annotation_removed(&gs_id, 0);
    ensure(cv.selected_graph_annotation == Some(0), "live selection on a different active sheet must stay untouched")?;
    ensure(cv.sheet_viewports.get(&gs_id).and_then(|vp| vp.selected_graph_annotation) == Some(1), "saved sheet_viewports selection must decrement")?;
    ensure(cv.image_gesture.as_ref().map(|g| g.target_index) == Some(1), "image_gesture target_index must decrement")?;
    cv.on_graph_annotation_removed(&gs_id, 1);
    ensure(cv.sheet_viewports.get(&gs_id).and_then(|vp| vp.selected_graph_annotation).is_none(), "saved selection must clear on match")?;
    ensure(cv.image_gesture.is_none(), "image_gesture must clear on match")?;
    Ok(())
}

#[test]
fn advisory_banner_displays_distinct_from_errors_and_dismisses_persistently() -> TestRes {
    let mut app = curvebook_ui_egui::UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-pow", "title": "Proportions", "kind": "parts_of_whole", "cols": 1, "rows": 3 }))?;
    exec(
        &mut app,
        "table.setCells",
        json!({ "sheet_id": "ds-pow", "edits": [
            { "row": 0, "col": 0, "subcol": 0, "value": 40.0 },
            { "row": 1, "col": 0, "subcol": 0, "value": 35.0 },
            { "row": 2, "col": 0, "subcol": 0, "value": 25.0 }
        ] }),
    )?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "gs-pow", "data_sheet_id": "ds-pow", "title": "Donut" }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "gs-pow" }))?;

    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.sync_views();
    let mut driver = make_commit_driver(app);
    driver.run_settled();

    ensure(has_widget(&driver, "canvas.advisory_banner"), "expected advisory banner for PartsOfWhole donut graph")?;
    ensure(!has_widget(&driver, "canvas.clipping_banner"), "advisory banner must render apart from clipping/error banner")?;

    driver.click_widget_id("canvas.advisory_banner.dismiss")?;
    ensure(driver.state().last_intent_error.is_none(), format!("advisory dismiss error: {:?}", driver.state().last_intent_error))?;
    driver.run_settled();

    let dismissed =
        driver.state().app.document().graph_sheet(&SheetId::new("gs-pow")).map(|g| g.spec.dismissed_advisories.clone()).unwrap_or_default();
    ensure(
        dismissed.iter().any(|c| c == "advisory_angle_encoding"),
        format!("expected advisory_angle_encoding in dismissed_advisories, got {dismissed:?}"),
    )?;
    ensure(!has_widget(&driver, "canvas.advisory_banner"), "advisory banner must hide after dismissal")?;

    undo_and_settle(&mut driver)?;
    ensure(has_widget(&driver, "canvas.advisory_banner"), "undo must restore dismissed advisory banner")?;
    Ok(())
}

#[test]
fn direct_series_label_canvas_drag_persists_offset_and_supports_undo() -> TestRes {
    let mut app = curvebook_ui_egui::UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-xy", "title": "XY", "kind": "xy", "cols": 3, "rows": 4 }))?;
    let mut x_edits = Vec::new();
    let mut y_edits = Vec::new();
    for r in 0..4 {
        x_edits.push(json!({ "row": r, "value": (r as f64) * 2.0 }));
        for c in 0..3 {
            y_edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": ((c + 1) * 10) as f64 + (r as f64) }));
        }
    }
    exec(&mut app, "table.setXCells", json!({ "sheet_id": "ds-xy", "edits": x_edits }))?;
    exec(&mut app, "table.setCells", json!({ "sheet_id": "ds-xy", "edits": y_edits }))?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "gs-xy", "data_sheet_id": "ds-xy", "title": "Direct Labels" }))?;
    for idx in 0..3 {
        exec(
            &mut app,
            "graph.setSeries",
            json!({ "sheet_id": "gs-xy", "series_index": idx, "connecting_line": { "kind": "PointToPoint", "stroke_width_pt": 1.0 } }),
        )?;
    }
    exec(&mut app, "sheet.select", json!({ "sheet_id": "gs-xy" }))?;

    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.sync_views();
    let mut driver = make_commit_driver(app);
    driver.run_settled();

    ensure(has_widget(&driver, "canvas.direct_label.0"), "expected direct label handle for series 0")?;
    ensure(has_widget(&driver, "canvas.direct_label.1"), "expected direct label handle for series 1")?;
    ensure(has_widget(&driver, "canvas.direct_label.2"), "expected direct label handle for series 2")?;

    let start = widget_center(&driver, "canvas.direct_label.0")?;
    driver.drag(start, start + Vec2::new(18.0, -14.0))?;
    ensure(driver.state().last_intent_error.is_none(), format!("direct label drag error: {:?}", driver.state().last_intent_error))?;

    let gs_id = SheetId::new("gs-xy");
    let offset = driver.state().app.document().graph_sheet(&gs_id).and_then(|g| g.spec.series.first()).and_then(|s| s.direct_label_offset_pt);
    ensure(
        offset.is_some_and(|(dx, dy)| dx > 1.0 && dy < -1.0),
        format!("expected persisted non-zero direct_label_offset_pt after drag, got {offset:?}"),
    )?;

    undo_and_settle(&mut driver)?;
    let undone_offset = driver.state().app.document().graph_sheet(&gs_id).and_then(|g| g.spec.series.first()).and_then(|s| s.direct_label_offset_pt);
    ensure(undone_offset.is_none(), format!("expected undo to clear direct_label_offset_pt, got {undone_offset:?}"))?;
    Ok(())
}

#[test]
fn live_caption_inspector_accesskit_ownership_review_and_locale_switch() -> TestRes {
    let (mut app, ds_id) = seed_xy_app(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[10.0, 12.0, 14.0, 16.0, 18.0, 20.0]);
    exec(&mut app, "graph.create", json!({ "data_sheet_id": ds_id.as_str(), "sheet_id": "gs-xy" }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "gs-xy" }))?;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.sync_views();

    let mut driver = make_commit_driver(app);
    driver.run_settled();

    // Open Graph Inspector `Annotations` tab and click "Customize live caption".
    driver.click_widget_id("inspector.graph.tab.annotations")?;
    ensure(has_widget(&driver, "inspector.graph.caption.init"), "expected Customize live caption button on Annotations tab")?;
    driver.click_widget_id("inspector.graph.caption.init")?;
    ensure(driver.state().last_intent_error.is_none(), format!("init_auto error: {:?}", driver.state().last_intent_error))?;
    ensure(has_widget(&driver, "inspector.graph.caption.span.0"), "expected rendered caption span 0 after init_auto")?;
    ensure(has_widget(&driver, "inspector.graph.caption.sync"), "expected Sync button after init_auto")?;
    ensure(has_widget(&driver, "inspector.graph.caption.reset"), "expected Reset button after init_auto")?;

    // Insert verbatim author prose, override `group_count:0` ("six complete days" = 6 complete days),
    // then clear one row via the engine and sync so the inspector shows `6 complete days → 5 complete days`.
    exec(
        &mut driver.state_mut().app,
        "graph.editCaption",
        json!({
            "sheet_id": "gs-xy",
            "action": "insert_prose",
            "span_id": "prose:note",
            "text": "Room temperature assay.",
            "insert_index": 0
        }),
    )?;
    exec(
        &mut driver.state_mut().app,
        "graph.editCaption",
        json!({
            "sheet_id": "gs-xy",
            "action": "override_fact",
            "span_id": "group_count:0",
            "text": "six complete days",
            "reviewed_value": "6",
            "unit": "complete days"
        }),
    )?;
    exec(&mut driver.state_mut().app, "table.clearCells", json!({ "sheet_id": ds_id.as_str(), "row": 5, "col": 0 }))?;
    exec(&mut driver.state_mut().app, "graph.editCaption", json!({ "sheet_id": "gs-xy", "action": "sync" }))?;
    sync_app_to_driver(&mut driver);
    driver.run_settled();

    let prose_entry = driver.frame_meta().find_by_widget_id("inspector.graph.caption.span.0").expect("prose span");
    ensure(
        prose_entry.label.contains("Author prose") && prose_entry.label.contains("Room temperature assay."),
        format!("unexpected prose label: {}", prose_entry.label),
    )?;
    let pending_entry = driver
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("inspector.graph.caption.span.") && e.label.contains("Needs review"))
        .expect("pending review span");
    ensure(
        pending_entry.label.contains("six complete days") && pending_entry.label.contains("6 complete days \u{2192} 5 complete days"),
        format!("unexpected pending review label: {}", pending_entry.label),
    )?;
    ensure(
        driver.frame_meta().entries.iter().any(|e| e.widget_id.starts_with("inspector.graph.caption.review.")),
        "expected Mark reviewed button for pending review span",
    )?;
    ensure(
        driver.frame_meta().entries.iter().any(|e| e.widget_id.starts_with("inspector.graph.caption.dismiss.")),
        "expected Dismiss reminder button for pending review span",
    )?;

    // Switch locale to German (`de`): UI ownership badge translates while author prose stays verbatim.
    driver.state_mut().app.set_locale("de");
    let mut de_tokens = curvebook_ui_kit::Tokens::for_mode(curvebook_ui_kit::UiThemeMode::Light);
    de_tokens.locale = "de";
    driver.set_tokens(de_tokens);
    sync_app_to_driver(&mut driver);
    driver.run_settled();
    let de_prose = driver.frame_meta().find_by_widget_id("inspector.graph.caption.span.0").expect("de prose span");
    ensure(
        de_prose.label.contains("Autorentext") && de_prose.label.contains("Room temperature assay."),
        format!("German locale must translate badge only, never author prose: {}", de_prose.label),
    )?;
    let de_pending = driver
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("inspector.graph.caption.span.") && e.label.contains("Prüfung nötig"))
        .expect("German pending review span");
    ensure(de_pending.label.contains("six complete days"), format!("German locale must keep literal wording: {}", de_pending.label))?;
    let de_unit_unknown = driver
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("inspector.graph.caption.span.") && e.label.contains("Einheiten der Y-Achse"))
        .expect("German localized linked unit_unknown clause");
    ensure(
        de_unit_unknown.label.contains("[Verknüpft] Einheiten der Y-Achse sind nicht angegeben."),
        format!("expected localized LinkedClause text in German, got: {}", de_unit_unknown.label),
    )?;

    // Switch back to English and verify plain labels (no raw IDs), "Update from data",
    // inline prose composer, and stale-linked-clause indicator instead of "[Linked]".
    driver.state_mut().app.set_locale("en");
    let mut en_tokens = curvebook_ui_kit::Tokens::for_mode(curvebook_ui_kit::UiThemeMode::Light);
    en_tokens.locale = "en";
    driver.set_tokens(en_tokens);
    exec(
        &mut driver.state_mut().app,
        "graph.editCaption",
        json!({ "sheet_id": "gs-xy", "action": "remove_placeholder", "span_id": "unit_unknown:Y" }),
    )?;
    exec(&mut driver.state_mut().app, "graph.setAxes", json!({ "sheet_id": "gs-xy", "y_axis": { "title": "Response (nM)" } }))?;
    exec(&mut driver.state_mut().app, "sheet.rename", json!({ "sheet_id": "gs-xy", "title": "Renamed Live Figure" }))?;
    sync_app_to_driver(&mut driver);
    driver.run_settled();

    let sync_btn = driver.frame_meta().find_by_widget_id("inspector.graph.caption.sync").expect("sync button");
    ensure(sync_btn.label == "Update from data", format!("expected plain Update from data label, got {}", sync_btn.label))?;
    let add_btn = driver.frame_meta().find_by_widget_id("inspector.graph.caption.add_prose").expect("add prose button");
    ensure(!add_btn.enabled && add_btn.disabled_reason.is_some(), "blank author note button must be disabled with reason")?;
    ensure(has_widget(&driver, "inspector.graph.caption.edit_prose.0"), "expected inline TextEdit for author prose span")?;
    for entry in driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("inspector.graph.caption.span.")) {
        ensure(
            !entry.label.contains("group_count:") && !entry.label.contains("unit_unknown:"),
            format!("raw clause ID leaked into inspector label: {}", entry.label),
        )?;
    }
    let stale_linked = driver
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("inspector.graph.caption.span.") && e.label.contains("Renamed Live Figure"))
        .expect("stale linked figure title span");
    ensure(
        stale_linked.label.contains("[Needs update]") && !stale_linked.label.contains("[Linked]"),
        format!("stale linked clause must not display [Linked]: {}", stale_linked.label),
    )?;
    Ok(())
}
