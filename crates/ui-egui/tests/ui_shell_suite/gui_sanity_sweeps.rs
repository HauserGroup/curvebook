//! Compact, data-driven universal GUI sanity sweeps.
//!
//! Instead of hand-writing per-screen tests, each sweep iterates canonical registries
//! (`EXAMPLE_PROJECTS`, `FrameInspectMeta::nodes`) and enforces a universal UX invariant:
//! 1. Every bundled example opens clean (all results `UpToDate`, zero errors, valid frame parity).
//! 2. Every visible enabled button produces a visual paint change when hovered.
//! 3. Hover tooltips never truncate (`ellipsized`) or clip outside the viewport.
//! 4. Visible enabled buttons are not silent dead clicks (clicking changes state or visuals).
#![forbid(unsafe_code)]

use crate::prelude::*;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use curvebook_engine::{EXAMPLE_PROJECTS, ExampleOpenMode, build_example_session_with_mode};
use curvebook_ui_egui::egui_shell::driver::extract_rendered_text_runs;
use egui::epaint::ClippedShape;

fn shape_fingerprint_in_rect(shapes: &[ClippedShape], target: Rect) -> u64 {
    let mut hasher = DefaultHasher::new();
    for clipped in shapes {
        if clipped.shape.visual_bounding_rect().intersects(target) {
            format!("{:?}", clipped.shape).hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn collect_visible_enabled_buttons(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> Vec<(String, Rect, bool)> {
    let vp = driver.viewport_rect();
    driver
        .frame_meta()
        .entries
        .iter()
        .filter(|n| {
            n.enabled
                && n.role.eq_ignore_ascii_case("button")
                && n.clipped_rect.is_positive()
                && n.clipped_rect.width() >= 4.0
                && n.clipped_rect.height() >= 4.0
                && vp.contains(n.clipped_rect.center())
        })
        .map(|n| {
            let is_selected = match n.value.as_ref() {
                Some(serde_json::Value::Bool(true)) => true,
                Some(serde_json::Value::String(s)) => s == "selected" || s == "true" || s == "active",
                _ => false,
            };
            (n.widget_id.clone(), n.clipped_rect, is_selected)
        })
        .collect()
}

fn collect_visible_widgets(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> Vec<(String, Rect)> {
    let vp = driver.viewport_rect();
    driver
        .frame_meta()
        .entries
        .iter()
        .filter(|n| {
            n.clipped_rect.is_positive() && n.clipped_rect.width() >= 4.0 && n.clipped_rect.height() >= 4.0 && vp.contains(n.clipped_rect.center())
        })
        .map(|n| (n.widget_id.clone(), n.clipped_rect))
        .collect()
}

fn canonical_surfaces() -> Result<Vec<(&'static str, UiApp)>, String> {
    let base = ShellFixture::rich_workspace_app();
    let mut surfaces = Vec::new();
    surfaces.push(("start_screen", UiApp::new()));

    for (name, sid) in [("data_xy", "ds-xy"), ("result_anova", "rs-anova"), ("graph_xy", "gs-xy"), ("layout_fig", "ls-fig")] {
        let mut app = base.clone();
        app.execute_command("sheet.select", json!({ "sheet_id": sid })).map_err(|e| format!("{name}: {e}"))?;
        if name == "graph_xy" || name == "layout_fig" {
            app.nav.inspector_open = true;
        }
        surfaces.push((name, app));
    }

    let mut print_app = base.clone();
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;
    print_app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
    print_app.open_print_dialog_for(Some(&gs_id));
    surfaces.push(("modal_print", print_app));

    let mut about_app = base;
    about_app.canvas_dialogs.active_dialog = ActiveDialog::About;
    surfaces.push(("modal_about", about_app));

    Ok(surfaces)
}

#[test]
fn bundled_examples_open_clean_and_render_without_errors() -> TestRes {
    let mut failures = Vec::new();
    for spec in EXAMPLE_PROJECTS {
        let session = match build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject) {
            Ok(s) => s,
            Err(err) => {
                failures.push(format!("[{}] build failed: {err}", spec.slug));
                continue;
            }
        };
        let doc = session.document();
        if doc.data_sheets.is_empty() {
            failures.push(format!("[{}] has no data sheets", spec.slug));
        }
        for rs in &doc.result_sheets {
            if rs.status != ResultStatus::UpToDate {
                failures.push(format!("[{}] result `{}` status is {:?} (expected UpToDate)", spec.slug, rs.title(), rs.status));
            }
        }
        let mut app = UiApp::from_session(session);
        app.sync_views();
        let driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        if let Some(err) = &driver.state().last_intent_error {
            failures.push(format!("[{}] intent error on open: {err}", spec.slug));
        }
        for v in driver.verify_pixel_to_hit_box_parity().violations {
            failures.push(format!("[{}] parity {}: {} — {}", spec.slug, v.check, v.widget_id, v.detail));
        }
    }
    if !failures.is_empty() {
        return Err(format!("bundled example sanity failures ({}):\n{}", failures.len(), failures.join("\n")));
    }
    Ok(())
}

#[test]
fn clickable_buttons_show_hover_visual_feedback() -> TestRes {
    let mut missing_hover = Vec::new();
    for (surface, app) in canonical_surfaces()? {
        let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        let buttons = collect_visible_enabled_buttons(&driver);
        for (wid, rect, _is_selected) in buttons {
            // Park pointer away from all controls to get clean baseline.
            let _ = driver.hover_at(Pos2::new(1.0, 1.0));
            let before = shape_fingerprint_in_rect(driver.clipped_shapes(), rect);
            if driver.hover_widget_id(&wid).is_err() {
                continue;
            }
            let after = shape_fingerprint_in_rect(driver.clipped_shapes(), rect);
            if before == after {
                missing_hover.push(format!("[{surface}] `{wid}` (rect {rect:?}) had zero visual delta on hover"));
            }
        }
    }
    if !missing_hover.is_empty() {
        return Err(format!("buttons with no hover visual feedback ({}):\n{}", missing_hover.len(), missing_hover.join("\n")));
    }
    Ok(())
}

#[test]
fn hover_tooltips_never_truncate_or_clip_outside_viewport() -> TestRes {
    let mut violations = Vec::new();
    for (surface, app) in canonical_surfaces()? {
        let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        let vp = driver.viewport_rect();
        let widgets = collect_visible_widgets(&driver);
        for (wid, _) in widgets {
            let _ = driver.hover_at(Pos2::new(1.0, 1.0));
            let baseline_runs = extract_rendered_text_runs(driver.clipped_shapes());
            let baseline_texts: std::collections::HashSet<String> = baseline_runs.into_iter().map(|r| r.full_text).collect();

            if driver.hover_widget_id(&wid).is_err() {
                continue;
            }
            for run in extract_rendered_text_runs(driver.clipped_shapes()) {
                if baseline_texts.contains(&run.full_text) {
                    continue;
                }
                if run.ellipsized {
                    violations.push(format!("[{surface}] `{wid}` hover popup text ellipsized: `{}`", run.full_text));
                }
                if run.text_rect.right() > vp.right() + 1.0
                    || run.text_rect.bottom() > vp.bottom() + 1.0
                    || run.text_rect.left() < vp.left() - 1.0
                    || run.text_rect.top() < vp.top() - 1.0
                {
                    violations
                        .push(format!("[{surface}] `{wid}` hover popup text clips viewport ({:?} vs {:?}): `{}`", run.text_rect, vp, run.full_text));
                }
            }
        }
    }
    if !violations.is_empty() {
        return Err(format!("tooltip truncation/clipping violations ({}):\n{}", violations.len(), violations.join("\n")));
    }
    Ok(())
}

#[test]
fn enabled_buttons_are_not_silent_dead_clicks() -> TestRes {
    let mut dead_clicks = Vec::new();
    for (surface, app) in canonical_surfaces()? {
        let probe_driver = make_shell_driver(app.clone(), ViewportMetrics::new(1280.0, 800.0, 1.0));
        let buttons = collect_visible_enabled_buttons(&probe_driver);
        for (wid, _, is_selected) in buttons {
            if is_selected {
                // Per I3.5, re-clicking an already-selected pick-one option is an intentional no-op.
                continue;
            }
            let mut driver = make_shell_driver(app.clone(), ViewportMetrics::new(1280.0, 800.0, 1.0));
            let doc_before = driver.state().app.document().clone();
            let modal_before = format!("{:?}", driver.state().app.canvas_dialogs.active_dialog);
            let shapes_before = shape_fingerprint_in_rect(driver.clipped_shapes(), driver.viewport_rect());

            if driver.click_widget_id(&wid).is_err() {
                continue;
            }
            let doc_after = driver.state().app.document();
            let modal_after = format!("{:?}", driver.state().app.canvas_dialogs.active_dialog);
            let err_after = driver.state().last_intent_error.is_some();
            let shapes_after = shape_fingerprint_in_rect(driver.clipped_shapes(), driver.viewport_rect());

            let changed = &doc_before != doc_after || modal_before != modal_after || err_after || shapes_before != shapes_after;
            if !changed {
                dead_clicks.push(format!("[{surface}] `{wid}` produced zero state or visual delta on click"));
            }
        }
    }
    if !dead_clicks.is_empty() {
        return Err(format!("silent dead-click buttons ({}):\n{}", dead_clicks.len(), dead_clicks.join("\n")));
    }
    Ok(())
}

fn json_diff_keys(a: &serde_json::Value, b: &serde_json::Value, path: &str, out: &mut Vec<String>) {
    if a == b || out.len() >= 4 {
        return;
    }
    match (a, b) {
        (serde_json::Value::Object(ma), serde_json::Value::Object(mb)) => {
            for k in ma.keys().chain(mb.keys()) {
                let va = ma.get(k).unwrap_or(&serde_json::Value::Null);
                let vb = mb.get(k).unwrap_or(&serde_json::Value::Null);
                if va != vb {
                    let next = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                    json_diff_keys(va, vb, &next, out);
                }
            }
        }
        (serde_json::Value::Array(aa), serde_json::Value::Array(ab)) if aa.len() == ab.len() => {
            for (i, (va, vb)) in aa.iter().zip(ab.iter()).enumerate() {
                if va != vb {
                    json_diff_keys(va, vb, &format!("{path}[{i}]"), out);
                }
            }
        }
        _ => out.push(format!("{path}: {a} -> {b}")),
    }
}

fn diff_summary(a: &curvebook_doc::ProjectDocument, b: &curvebook_doc::ProjectDocument) -> String {
    let va = serde_json::to_value((&a.graph_sheets, &a.layout_sheets, &a.data_sheets)).unwrap_or(serde_json::Value::Null);
    let vb = serde_json::to_value((&b.graph_sheets, &b.layout_sheets, &b.data_sheets)).unwrap_or(serde_json::Value::Null);
    let mut diffs = Vec::new();
    json_diff_keys(&va, &vb, "", &mut diffs);
    diffs.join("; ")
}

fn doc_content_equal(a: &curvebook_doc::ProjectDocument, b: &curvebook_doc::ProjectDocument) -> bool {
    let norm_graphs = |gs: &[curvebook_doc::GraphSheet]| -> Vec<curvebook_doc::GraphSheet> {
        gs.iter()
            .cloned()
            .map(|mut g| {
                g.initialized = true;
                g
            })
            .collect()
    };
    a.data_sheets == b.data_sheets
        && a.info_sheets == b.info_sheets
        && a.result_sheets == b.result_sheets
        && norm_graphs(&a.graph_sheets) == norm_graphs(&b.graph_sheets)
        && a.layout_sheets == b.layout_sheets
}

/// Round-trip equality for `A -> B -> A` sweeps: keeps all visual fields strict while ignoring
/// `style_overrides` bits (explicitly clicking back to a default shape intentionally pins it
/// under schema v14 so graph-level style roles will not clobber the user's explicit selection).
fn doc_round_trip_equal(a: &curvebook_doc::ProjectDocument, b: &curvebook_doc::ProjectDocument) -> bool {
    let norm_graphs = |gs: &[curvebook_doc::GraphSheet]| -> Vec<curvebook_doc::GraphSheet> {
        gs.iter()
            .cloned()
            .map(|mut g| {
                g.initialized = true;
                for s in &mut g.spec.series {
                    s.style_overrides = curvebook_doc::SeriesStyleOverrideFlags::default();
                }
                g
            })
            .collect()
    };
    a.data_sheets == b.data_sheets
        && a.info_sheets == b.info_sheets
        && a.result_sheets == b.result_sheets
        && norm_graphs(&a.graph_sheets) == norm_graphs(&b.graph_sheets)
        && a.layout_sheets == b.layout_sheets
}

#[test]
fn mutating_buttons_are_reverted_by_undo() -> TestRes {
    let mut un_undoable = Vec::new();
    let mut tested_mutations = 0usize;
    for (surface, app) in canonical_surfaces()? {
        let probe_driver = make_shell_driver(app.clone(), ViewportMetrics::new(1280.0, 800.0, 1.0));
        let buttons = collect_visible_enabled_buttons(&probe_driver);
        for (wid, _, is_selected) in buttons {
            if is_selected || wid.contains("undo") || wid.contains("redo") || wid == "toolbar.open_example" {
                continue;
            }
            let mut driver = make_shell_driver(app.clone(), ViewportMetrics::new(1280.0, 800.0, 1.0));
            let doc_before = driver.state().app.document().clone();
            if driver.click_widget_id(&wid).is_err() {
                continue;
            }
            let doc_after_click = driver.state().app.document().clone();
            if doc_content_equal(&doc_before, &doc_after_click) {
                continue;
            }
            tested_mutations += 1;
            let _ = driver.press_key("Z", KeyModifiers { ctrl: true, ..Default::default() });
            let doc_after_undo = driver.state().app.document();
            if !doc_content_equal(&doc_before, doc_after_undo) {
                let changed_at_all = !doc_content_equal(&doc_after_click, doc_after_undo);
                un_undoable.push(format!(
                    "[{surface}] `{wid}` mutated document, but Ctrl+Z {}",
                    if changed_at_all { "did not restore prior state" } else { "did NOTHING" }
                ));
            }
        }
    }
    println!("mutating_buttons_are_reverted_by_undo: tested {tested_mutations} mutating clicks");
    if !un_undoable.is_empty() {
        return Err(format!("mutations not reverted by Ctrl+Z ({}):\n{}", un_undoable.len(), un_undoable.join("\n")));
    }
    Ok(())
}

fn looks_like_machine_token(token: &str) -> bool {
    let t = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '.' && c != ':');
    if t.len() < 4 {
        return false;
    }
    // Rust debug/path syntax
    if t.contains("::") || t.starts_with("Some(") || t.starts_with("Err(") || t.starts_with("Ok(") {
        return true;
    }
    // snake_case identifiers (e.g. text_outside_canvas, sheet_id), excluding file paths / extensions
    if t.contains('_') && !t.contains('/') && !t.starts_with('.') {
        let parts: Vec<&str> = t.split('_').collect();
        if parts.len() >= 2
            && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
            && parts[0].len() >= 2
        {
            return true;
        }
    }
    // Unresolved i18n keys like `menu.file.open` (3+ lowercase dot segments, excluding .curvebook.d / URLs / numeric versions)
    if !t.starts_with('.') && !t.contains('@') && !t.contains("curvebook.org") && !t.contains("hausergroup.org") {
        let dot_parts: Vec<&str> = t.split('.').collect();
        if dot_parts.len() >= 3
            && dot_parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
            && dot_parts.iter().any(|p| p.chars().any(|c| c.is_ascii_lowercase()))
        {
            return true;
        }
    }
    false
}

#[test]
fn no_machine_text_leaked_in_rendered_ui() -> TestRes {
    let mut leaks = Vec::new();
    for (surface, app) in canonical_surfaces()? {
        let driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        for run in extract_rendered_text_runs(driver.clipped_shapes()) {
            for word in run.full_text.split_whitespace() {
                if looks_like_machine_token(word) {
                    leaks.push(format!("[{surface}] leaked machine token `{word}` in `{}`", run.full_text));
                }
            }
        }
    }
    if !leaks.is_empty() {
        return Err(format!("machine text leaked to UI ({}):\n{}", leaks.len(), leaks.join("\n")));
    }
    Ok(())
}

#[test]
fn preset_and_toggle_round_trips_leave_no_ghost_state() -> TestRes {
    use std::collections::BTreeMap;

    let base = ShellFixture::rich_workspace_app();
    let specs: [(&str, &str, Option<&str>); 7] = [
        ("data_xy_insp", "ds-xy", None),
        ("layout_fig_insp", "ls-fig", None),
        ("graph_insp_data", "gs-xy", Some("inspector.graph.tab.data")),
        ("graph_insp_axes", "gs-xy", Some("inspector.graph.tab.axes")),
        ("graph_insp_legends", "gs-xy", Some("inspector.graph.tab.legends")),
        ("graph_insp_annotations", "gs-xy", Some("inspector.graph.tab.annotations")),
        ("graph_insp_canvas", "gs-xy", Some("inspector.graph.tab.canvas")),
    ];

    let make_surface = |sid: &str, tab_wid: Option<&str>| -> Result<EguiHumanPathDriver<'static, ShellTestState>, String> {
        let mut app = base.clone();
        app.execute_command("sheet.select", json!({ "sheet_id": sid })).map_err(|e| e.to_string())?;
        let tokens = curvebook_ui_egui::egui_shell::Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = crate::common::make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1440.0, 900.0, 1.0),
            tokens,
        );
        let _ = drv.click_widget_id("toolbar.pane_inspector");
        if let Some(tw) = tab_wid {
            let _ = crate::helpers::inspector_click(&mut drv, tw);
        }
        Ok(drv)
    };

    let mut ghost_leaks = Vec::new();
    let mut tested_pairs = 0usize;

    for (surface, sid, tab_wid) in specs {
        let probe = make_surface(sid, tab_wid)?;
        let vp = probe.viewport_rect();

        let mut groups: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
        let mut toggles: Vec<String> = Vec::new();
        let insp_count = probe.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("inspector.")).count();
        for n in &probe.frame_meta().entries {
            if !n.enabled || !n.clipped_rect.is_positive() || !vp.contains(n.clipped_rect.center()) {
                continue;
            }
            let role_lc = n.role.to_ascii_lowercase();
            if role_lc == "checkbox" || role_lc == "switch" {
                toggles.push(n.widget_id.clone());
                continue;
            }
            if matches!(role_lc.as_str(), "button" | "radio" | "toggle" | "tab")
                && n.widget_id.starts_with("inspector.")
                && !n.widget_id.starts_with("inspector.graph.tab.")
                && n.widget_id != "inspector.layout.grid.reflow"
                && let Some((prefix, _)) = n.widget_id.rsplit_once('.')
            {
                let is_sel = match n.value.as_ref() {
                    Some(serde_json::Value::Bool(true)) => true,
                    Some(serde_json::Value::String(s)) => matches!(s.as_str(), "selected" | "true" | "active" | "on"),
                    Some(serde_json::Value::Object(m)) => m.get("selected").and_then(serde_json::Value::as_bool) == Some(true),
                    _ => false,
                };
                groups.entry(prefix.to_owned()).or_default().push((n.widget_id.clone(), is_sel));
            }
        }
        println!("[{surface}] inspector_widgets={insp_count} groups={} toggles={}", groups.len(), toggles.len());

        // Test pick-one groups: A -> B -> A
        for (prefix, items) in groups {
            let selected: Vec<&str> = items.iter().filter(|(_, s)| *s).map(|(id, _)| id.as_str()).collect();
            if selected.len() != 1 || items.len() < 2 {
                continue;
            }
            let a_wid = selected[0];
            for (b_wid, is_sel) in &items {
                if *is_sel {
                    continue;
                }
                let mut drv = make_surface(sid, tab_wid)?;
                let doc_a = drv.state().app.document().clone();
                if drv.click_widget_id(b_wid).is_err() {
                    continue;
                }
                let doc_b = drv.state().app.document().clone();
                if doc_content_equal(&doc_a, &doc_b) {
                    continue;
                }
                tested_pairs += 1;
                if drv.click_widget_id(a_wid).is_err() {
                    ghost_leaks.push(format!("[{surface}] group `{prefix}`: `{a_wid}` -> `{b_wid}` hid or disabled `{a_wid}`"));
                    continue;
                }
                let doc_back = drv.state().app.document();
                if !doc_round_trip_equal(&doc_a, doc_back) {
                    ghost_leaks
                        .push(format!("[{surface}] group `{prefix}`: `{a_wid}` -> `{b_wid}` -> `{a_wid}` ghost: {}", diff_summary(&doc_a, doc_back)));
                }
            }
        }

        // Test toggles/checkboxes: A -> B -> A
        for wid in toggles {
            let mut drv = make_surface(sid, tab_wid)?;
            let doc_a = drv.state().app.document().clone();
            if drv.click_widget_id(&wid).is_err() {
                continue;
            }
            let doc_b = drv.state().app.document().clone();
            if doc_content_equal(&doc_a, &doc_b) {
                continue;
            }
            tested_pairs += 1;
            if drv.click_widget_id(&wid).is_err() {
                ghost_leaks.push(format!("[{surface}] toggle `{wid}` disappeared/disabled after first click"));
                continue;
            }
            let doc_back = drv.state().app.document();
            if !doc_round_trip_equal(&doc_a, doc_back) {
                ghost_leaks.push(format!("[{surface}] toggle `{wid}` A -> B -> A ghost: {}", diff_summary(&doc_a, doc_back)));
            }
        }
    }

    println!("preset_and_toggle_round_trips_leave_no_ghost_state: tested {tested_pairs} round-trips");
    if !ghost_leaks.is_empty() {
        return Err(format!("preset/toggle round-trip ghost state ({}):\n{}", ghost_leaks.len(), ghost_leaks.join("\n")));
    }
    Ok(())
}

#[test]
fn modal_chrome_and_footer_audit() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let ds_id = SheetId::try_new("ds-xy").map_err(|e| e.to_string())?;
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;
    let rs_id = SheetId::try_new("rs-anova").map_err(|e| e.to_string())?;
    let ls_id = SheetId::try_new("ls-fig").map_err(|e| e.to_string())?;

    let mut modals: Vec<(&str, UiApp)> = Vec::new();
    let push_modal = |list: &mut Vec<(&'static str, UiApp)>, name: &'static str, mut app: UiApp, f: &dyn Fn(&mut UiApp)| {
        f(&mut app);
        list.push((name, app));
    };

    push_modal(&mut modals, "about", base.clone(), &|a| {
        a.canvas_dialogs.active_dialog = ActiveDialog::About;
    });
    push_modal(&mut modals, "cite", base.clone(), &|a| {
        a.canvas_dialogs.active_dialog = ActiveDialog::Cite;
    });
    push_modal(&mut modals, "print", base.clone(), &|a| {
        a.open_print_dialog_for(Some(&gs_id));
    });
    push_modal(&mut modals, "export_figure", base.clone(), &|a| {
        a.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id);
    });
    push_modal(&mut modals, "format_selected_points", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_format_selected_points(&doc, &gs_id, vec![(0, 0)]);
    });
    push_modal(&mut modals, "exclude_with_reason", base.clone(), &|a| {
        a.canvas_dialogs.open_exclude_with_reason(ds_id.clone(), vec![curvebook_tools::GridCellCoord::new(0, 0, 0)]);
    });
    push_modal(&mut modals, "convert_archetype", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_convert_archetype(&doc, &ds_id);
    });
    push_modal(&mut modals, "analyze_dialog", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_analyze_dialog(&doc, &ds_id);
    });
    push_modal(&mut modals, "edit_parameters", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_edit_parameters(&doc, &rs_id);
    });
    push_modal(&mut modals, "power_wizard", base.clone(), &|a| {
        a.canvas_dialogs.open_power_wizard();
    });
    push_modal(&mut modals, "pairwise_comparisons", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_pairwise_comparisons(&doc, &gs_id);
    });
    push_modal(&mut modals, "page_layout_composer", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_page_layout_composer(&doc, &ls_id);
    });
    push_modal(&mut modals, "apply_style_from", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_apply_style_from(&doc, &gs_id);
    });
    push_modal(&mut modals, "simulate_distributions", base.clone(), &|a| {
        a.canvas_dialogs.open_simulate_distributions();
    });

    let mut issues = Vec::new();
    for (name, app) in modals {
        let mut drv = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        let dlg_rect = drv.state().dialog_rect_pt;
        let modal_buttons: Vec<_> = drv
            .frame_meta()
            .entries
            .iter()
            .filter(|e| {
                e.role.eq_ignore_ascii_case("button") && e.z_layer == curvebook_ui_egui::inspect::ZLayer::ModalDialog && e.clipped_rect.is_positive()
            })
            .cloned()
            .collect();

        if let Some(dr) = dlg_rect {
            let mid_x = dr.center().x;
            let cancel_btn = modal_buttons.iter().find(|b| b.label.eq_ignore_ascii_case("cancel") || b.widget_id == "modal.cancel");
            let has_ok = modal_buttons.iter().any(|b| b.label.eq_ignore_ascii_case("ok") || b.widget_id == "modal.ok");
            let apply_btn = modal_buttons.iter().find(|b| b.label.eq_ignore_ascii_case("apply"));

            if let Some(c) = cancel_btn
                && c.clipped_rect.right() < mid_x
            {
                issues.push(format!(
                    "[{name}] I5.1: `Cancel` ({}) is left-aligned (right={:.1} < modal mid_x={:.1})",
                    c.widget_id,
                    c.clipped_rect.right(),
                    mid_x
                ));
            }
            if let Some(a) = apply_btn
                && !has_ok
            {
                issues.push(format!("[{name}] I5.3: primary button is labeled `Apply` ({}) with no separate `OK`/commit button", a.widget_id));
            }
        } else {
            issues.push(format!("[{name}] modal rendered with no dialog_rect_pt"));
        }

        // Check Esc dismissal
        let _ = drv.press_key("Escape", KeyModifiers::default());
        if drv.state().app.canvas_dialogs.active_dialog != ActiveDialog::None {
            issues.push(format!("[{name}] pressing Esc did not close modal (remained {:?})", drv.state().app.canvas_dialogs.active_dialog));
        }
    }

    if !issues.is_empty() {
        return Err(format!("modal chrome/footer audit issues ({}):\n{}", issues.len(), issues.join("\n")));
    }
    Ok(())
}

#[test]
fn bundled_examples_rendered_scene_preflight() -> TestRes {
    let mut issues = Vec::new();
    for spec in EXAMPLE_PROJECTS {
        let session = match build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject) {
            Ok(s) => s,
            Err(err) => {
                issues.push(format!("[{}] build failed: {err}", spec.slug));
                continue;
            }
        };
        let sheet_ids: Vec<(String, SheetId)> = session
            .document()
            .graph_sheets
            .iter()
            .map(|g| (format!("graph:{}", g.title), g.id.clone()))
            .chain(session.document().layout_sheets.iter().map(|l| (format!("layout:{}", l.title), l.id.clone())))
            .collect();
        for (label, sid) in sheet_ids {
            match session.render_sheet_scene(&sid) {
                Ok(scene) => {
                    for w in &scene.warnings {
                        issues.push(format!("[{} / {label}] scene warning {}: {}", spec.slug, w.code, w.message));
                    }
                    for pf in curvebook_chart::preflight_check_scene(&scene) {
                        if !pf.severity.eq_ignore_ascii_case("info") {
                            issues.push(format!("[{} / {label}] preflight [{}] {}: {}", spec.slug, pf.severity, pf.code, pf.message));
                        }
                    }
                }
                Err(err) => issues.push(format!("[{} / {label}] render_sheet_scene failed: {err}", spec.slug)),
            }
        }
    }
    if !issues.is_empty() {
        return Err(format!("bundled example scene preflight issues ({}):\n{}", issues.len(), issues.join("\n")));
    }
    Ok(())
}

#[test]
fn cross_region_duplicate_labels() -> TestRes {
    use curvebook_ui_egui::egui_shell::driver::classify_entry_region;
    use std::collections::BTreeMap;

    let mut dupes = Vec::new();
    let mut surfaces = canonical_surfaces()?;
    // Also add Split View (Data + Graph)
    let mut split_app = ShellFixture::rich_workspace_app();
    let _ = split_app.execute_command("sheet.select", json!({ "sheet_id": "ds-xy" }));
    split_app.split.enabled = true;
    split_app.split.secondary_sheet_id = SheetId::try_new("gs-xy").ok();
    surfaces.push(("split_data_graph", split_app));

    for (surface, app) in surfaces {
        if surface.starts_with("modal_") {
            continue;
        }
        let drv = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
        let vp = drv.viewport_rect();
        let mut by_label: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for n in &drv.frame_meta().entries {
            if !n.role.eq_ignore_ascii_case("button") || !n.clipped_rect.is_positive() || !vp.contains(n.clipped_rect.center()) {
                continue;
            }
            let lbl = n.label.trim();
            if lbl.len() < 2 || matches!(lbl, "×" | "+" | "−" | "⋯" | "«" | "»" | "<" | ">" | "X" | "Y") {
                continue;
            }
            let region = format!("{:?}", classify_entry_region(n));
            by_label.entry(lbl.to_owned()).or_default().push((region, n.widget_id.clone()));
        }
        for (lbl, hits) in by_label {
            if hits.len() > 1 {
                let regions: std::collections::BTreeSet<&str> = hits.iter().map(|(r, _)| r.as_str()).collect();
                if regions.len() < 2 {
                    continue;
                }
                // Documented rail-chevron exemptions (`I4.4`): pane-collapse/expand chevrons intentionally
                // pair with the TopChrome View-menu pane toggles using the same accessible pane name.
                let is_documented_rail_pair = hits.iter().all(|(_, wid)| {
                    matches!(
                        wid.as_str(),
                        "toolbar.pane_navigator" | "nav.collapse_rail" | "nav.rail.expand" | "toolbar.pane_family" | "family.rail.toggle"
                    )
                });
                if is_documented_rail_pair {
                    continue;
                }
                let desc: Vec<String> = hits.iter().map(|(r, w)| format!("{r}:{w}")).collect();
                dupes.push(format!("[{surface}] duplicate label `{lbl}` -> {}", desc.join(", ")));
            }
        }
    }
    if !dupes.is_empty() {
        return Err(format!("duplicate visible button labels ({}):\n{}", dupes.len(), dupes.join("\n")));
    }
    Ok(())
}

#[test]
fn disabled_controls_have_human_reason() -> TestRes {
    let mut missing = Vec::new();
    for (surface, app) in canonical_surfaces()? {
        let drv = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
        let vp = drv.viewport_rect();
        for n in &drv.frame_meta().entries {
            if n.enabled || !n.clipped_rect.is_positive() || !vp.contains(n.clipped_rect.center()) {
                continue;
            }
            let role_lc = n.role.to_ascii_lowercase();
            if !matches!(role_lc.as_str(), "button" | "checkbox" | "switch" | "radio" | "tab") {
                continue;
            }
            let reason = n.disabled_reason.as_deref().map(str::trim).unwrap_or("");
            if reason.is_empty() {
                missing.push(format!("[{surface}] disabled {} `{}` (`{}`) has no disabled_reason", n.role, n.widget_id, n.label));
            }
        }
    }
    if !missing.is_empty() {
        return Err(format!("disabled controls lacking disabled_reason ({}):\n{}", missing.len(), missing.join("\n")));
    }
    Ok(())
}

#[test]
fn direct_manipulation_undo_audit() -> TestRes {
    let mut issues = Vec::new();
    let base = ShellFixture::rich_workspace_app();

    // 1. Toggle an Inspector switch on Graph -> Ctrl+Z
    {
        let mut app = base.clone();
        app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
        let tokens = curvebook_ui_egui::egui_shell::Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = crate::common::make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1440.0, 900.0, 1.0),
            tokens,
        );
        let _ = drv.click_widget_id("toolbar.pane_inspector");
        let _ = crate::helpers::inspector_click(&mut drv, "inspector.graph.tab.legends");
        let doc_before = drv.state().app.document().clone();
        if drv.click_widget_id("inspector.graph.legend_visible").is_ok() {
            let doc_after = drv.state().app.document().clone();
            if !doc_content_equal(&doc_before, &doc_after) {
                let _ = drv.press_key("Z", KeyModifiers { ctrl: true, ..Default::default() });
                if !doc_content_equal(&doc_before, drv.state().app.document()) {
                    issues.push(String::from("[inspector] toggle `inspector.graph.legend_visible` was NOT reverted by Ctrl+Z"));
                }
            }
        }
    }

    // 2. Edit a Data Grid cell via keyboard -> Enter -> Ctrl+Z
    {
        let mut app = base.clone();
        app.execute_command("sheet.select", json!({ "sheet_id": "ds-xy" })).map_err(|e| e.to_string())?;
        let tokens = curvebook_ui_egui::egui_shell::Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = crate::common::make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1440.0, 900.0, 1.0),
            tokens,
        );
        let doc_before = drv.state().app.document().clone();
        if let Some(cell) = drv.frame_meta().entries.iter().find(|e| e.widget_id.starts_with("grid.cell.") && e.clipped_rect.is_positive()).cloned() {
            let _ = drv.click_at(cell.clipped_rect.center());
            let _ = drv.type_text("999.5");
            let _ = drv.press_key("Enter", KeyModifiers::default());
            let doc_after = drv.state().app.document().clone();
            if doc_content_equal(&doc_before, &doc_after) {
                issues.push(format!("[data_grid] typing into `{}` + Enter did not mutate document", cell.widget_id));
            } else {
                let _ = drv.press_key("Z", KeyModifiers { ctrl: true, ..Default::default() });
                if !doc_content_equal(&doc_before, drv.state().app.document()) {
                    issues.push(format!("[data_grid] cell edit on `{}` was NOT reverted by Ctrl+Z", cell.widget_id));
                }
            }
        }
    }

    // 3. Drag a Layout panel -> Ctrl+Z
    {
        let mut app = base;
        app.execute_command("sheet.select", json!({ "sheet_id": "ls-fig" })).map_err(|e| e.to_string())?;
        let tokens = curvebook_ui_egui::egui_shell::Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = crate::common::make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1440.0, 900.0, 1.0),
            tokens,
        );
        let doc_before = drv.state().app.document().clone();
        if let Some(canvas_rect) = drv.state().canvas_rect_pt {
            let start = Pos2::new(canvas_rect.left() + 140.0, canvas_rect.top() + 140.0);
            let end = Pos2::new(start.x + 60.0, start.y + 40.0);
            let _ = drv.drag(start, end);
            let doc_after = drv.state().app.document().clone();
            if !doc_content_equal(&doc_before, &doc_after) {
                let _ = drv.press_key("Z", KeyModifiers { ctrl: true, ..Default::default() });
                if !doc_content_equal(&doc_before, drv.state().app.document()) {
                    issues.push(String::from("[layout_canvas] dragging a layout panel was NOT reverted by Ctrl+Z"));
                }
            }
        }
    }

    if !issues.is_empty() {
        return Err(format!("direct-manipulation Ctrl+Z issues ({}):\n{}", issues.len(), issues.join("\n")));
    }
    Ok(())
}

#[test]
fn truncation_collision_sweep() -> TestRes {
    let mut issues = Vec::new();
    for (surface, app) in canonical_surfaces()? {
        for (cfg, w, h) in [("1024x700", 1024.0, 700.0), ("1280x800", 1280.0, 800.0)] {
            let drv = make_shell_driver(app.clone(), ViewportMetrics::new(w, h, 1.0));
            let vp = drv.viewport_rect();
            for n in &drv.frame_meta().entries {
                if !n.ellipsized || !n.clipped_rect.is_positive() || !vp.contains(n.clipped_rect.center()) {
                    continue;
                }
                let role_lc = n.role.to_ascii_lowercase();
                if matches!(role_lc.as_str(), "tab" | "button" | "radio" | "spinbutton" | "combobox") {
                    issues.push(format!("[{surface}/{cfg}] ellipsized {} `{}`: `{}`", n.role, n.widget_id, n.label));
                }
            }
        }
    }
    if !issues.is_empty() {
        return Err(format!("truncated interactive tabs/buttons ({}):\n{}", issues.len(), issues.join("\n")));
    }
    Ok(())
}

fn shape_has_visible_affordance(shape: &egui::Shape, target: Rect, modal_bg: Option<egui::Color32>, role_lc: &str) -> bool {
    match shape {
        egui::Shape::Rect(rs) => {
            let r = rs.rect;
            let has_stroke = rs.stroke.width > 0.0 && rs.stroke.color.a() > 0;
            let has_fill = rs.fill.a() > 0 && modal_bg.is_none_or(|bg| rs.fill != bg);
            if !(has_stroke || has_fill) {
                return false;
            }
            if role_lc == "spinbutton" {
                // `unit_spinners` records the full label + stepper row rect; accept a bordered/filled
                // value box painted inside that row.
                return r.intersects(target)
                    && r.width() >= 20.0
                    && r.height() >= 14.0
                    && r.width() <= target.width() + 12.0
                    && r.height() <= target.height() + 12.0;
            }
            if role_lc == "tab" {
                // Accept either a boxed pill tab OR an underline tab-bar baseline/indicator intersecting
                // the tab's bottom edge (`modal_underline_tab_bar`).
                let is_underline = r.intersects(target.expand(4.0)) && r.height() <= 4.0 && r.width() >= (target.width() * 0.4).max(12.0);
                if is_underline {
                    return true;
                }
            }
            r.intersects(target)
                && r.width() <= target.width() + 24.0
                && r.height() <= target.height() + 20.0
                && r.width() >= (target.width() * 0.5).max(8.0)
                && r.height() >= (target.height() * 0.5).max(8.0)
        }
        egui::Shape::LineSegment { points, stroke } if role_lc == "disclosure" => {
            let has_stroke = stroke.width > 0.0 && stroke.color.a() > 0;
            has_stroke && target.contains(points[0]) && target.contains(points[1])
        }
        egui::Shape::LineSegment { points, stroke } if role_lc == "tab" => {
            let has_stroke = stroke.width > 0.0 && stroke.color.a() > 0;
            if !has_stroke {
                return false;
            }
            let min_x = points[0].x.min(points[1].x);
            let max_x = points[0].x.max(points[1].x);
            let min_y = points[0].y.min(points[1].y);
            let max_y = points[0].y.max(points[1].y);
            let seg_rect = Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y));
            seg_rect.intersects(target.expand(6.0)) && (max_x - min_x) >= (target.width() * 0.4).max(12.0)
        }
        egui::Shape::Circle(cs) => {
            target.contains(cs.center)
                && ((cs.stroke.width > 0.0 && cs.stroke.color.a() > 0) || (cs.fill.a() > 0 && modal_bg.is_none_or(|bg| cs.fill != bg)))
        }
        egui::Shape::Vec(v) => v.iter().any(|s| shape_has_visible_affordance(s, target, modal_bg, role_lc)),
        _ => false,
    }
}

fn find_modal_bg(shapes: &[ClippedShape], dlg_rect: Rect) -> Option<(usize, egui::Color32)> {
    fn walk(s: &egui::Shape, dlg: Rect) -> Option<egui::Color32> {
        match s {
            egui::Shape::Rect(rs)
                if (rs.rect.width() - dlg.width()).abs() < 16.0 && (rs.rect.height() - dlg.height()).abs() < 16.0 && rs.fill.a() > 0 =>
            {
                Some(rs.fill)
            }
            egui::Shape::Vec(v) => v.iter().find_map(|c| walk(c, dlg)),
            _ => None,
        }
    }
    shapes.iter().enumerate().rev().find_map(|(idx, c)| walk(&c.shape, dlg_rect).map(|bg| (idx, bg)))
}

fn top_modal_title_style(shapes: &[ClippedShape], dlg_rect: Rect, modal_start_idx: usize) -> Option<(String, f32, String)> {
    let mut best: Option<(f32, String, f32, String)> = None;
    fn walk(s: &egui::Shape, dlg: Rect, best: &mut Option<(f32, String, f32, String)>) {
        match s {
            egui::Shape::Text(ts) => {
                let r = ts.galley.rect.translate(ts.pos.to_vec2());
                let txt = ts.galley.job.text.trim();
                if !txt.is_empty()
                    && txt != "×"
                    && dlg.contains(r.center())
                    && r.top() <= dlg.top() + 48.0
                    && let Some(sec) = ts.galley.job.sections.first()
                {
                    let y = r.top();
                    if best.as_ref().is_none_or(|(by, _, _, _)| y < *by) {
                        *best = Some((y, txt.to_owned(), sec.format.font_id.size, format!("{:?}", sec.format.font_id.family)));
                    }
                }
            }
            egui::Shape::Vec(v) => {
                for c in v {
                    walk(c, dlg, best);
                }
            }
            _ => {}
        }
    }
    for c in shapes.iter().skip(modal_start_idx) {
        walk(&c.shape, dlg_rect, &mut best);
    }
    best.map(|(_, txt, sz, fam)| (txt, sz, fam))
}

#[test]
fn modal_resting_affordance_and_title_consistency() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let ds_id = SheetId::try_new("ds-xy").map_err(|e| e.to_string())?;
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;
    let rs_id = SheetId::try_new("rs-anova").map_err(|e| e.to_string())?;
    let ls_id = SheetId::try_new("ls-fig").map_err(|e| e.to_string())?;

    let mut modals: Vec<(&'static str, UiApp)> = Vec::new();
    let mut add = |name: &'static str, mut app: UiApp, f: &dyn Fn(&mut UiApp)| {
        f(&mut app);
        modals.push((name, app));
    };

    add("about", base.clone(), &|a| a.canvas_dialogs.active_dialog = ActiveDialog::About);
    add("cite", base.clone(), &|a| a.canvas_dialogs.active_dialog = ActiveDialog::Cite);
    add("print", base.clone(), &|a| a.open_print_dialog_for(Some(&gs_id)));
    add("export_figure", base.clone(), &|a| a.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id));
    add("format_selected_points", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_format_selected_points(&doc, &gs_id, vec![(0, 0)]);
    });
    add("exclude_with_reason", base.clone(), &|a| {
        a.canvas_dialogs.open_exclude_with_reason(ds_id.clone(), vec![curvebook_tools::GridCellCoord::new(0, 0, 0)]);
    });
    add("convert_archetype", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_convert_archetype(&doc, &ds_id);
    });
    add("analyze_dialog", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_analyze_dialog(&doc, &ds_id);
    });
    add("edit_parameters", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_edit_parameters(&doc, &rs_id);
    });
    add("power_wizard", base.clone(), &|a| a.canvas_dialogs.open_power_wizard());
    add("pairwise_comparisons", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_pairwise_comparisons(&doc, &gs_id);
    });
    add("page_layout_composer", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_page_layout_composer(&doc, &ls_id);
    });
    add("apply_style_from", base.clone(), &|a| {
        let _ = a.canvas_dialogs.open_apply_style_from(&doc, &gs_id);
    });
    add("simulate_distributions", base.clone(), &|a| a.canvas_dialogs.open_simulate_distributions());
    add("csv_export_all", base.clone(), &|a| {
        a.canvas_dialogs.active_dialog = ActiveDialog::CsvExportOptions(curvebook_ui_egui::dialogs_canvas::CsvExportTargetKind::AllDataTables);
    });

    let mut invisible = Vec::new();
    let mut title_styles: Vec<(String, String, f32, String)> = Vec::new();

    for (name, app) in modals {
        let drv = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        let Some(dlg_rect) = drv.state().dialog_rect_pt else {
            continue;
        };
        let shapes = drv.clipped_shapes();
        let (modal_start_idx, modal_bg) = match find_modal_bg(shapes, dlg_rect) {
            Some((idx, bg)) => (idx, Some(bg)),
            None => (0, None),
        };

        if let Some((txt, sz, fam)) = top_modal_title_style(shapes, dlg_rect, modal_start_idx) {
            title_styles.push((name.to_owned(), txt, sz, fam));
        }

        for n in &drv.frame_meta().entries {
            if !n.enabled || n.z_layer != curvebook_ui_egui::inspect::ZLayer::ModalDialog || !n.clipped_rect.is_positive() {
                continue;
            }
            let role_lc = n.role.to_ascii_lowercase();
            if !matches!(role_lc.as_str(), "button" | "radio" | "textbox" | "spinbutton" | "combobox" | "tab") {
                continue;
            }
            if n.label.trim() == "×" || n.widget_id.ends_with(".close") || n.widget_id.contains("help_email") || n.widget_id.contains("method_ref") {
                continue;
            }
            let check_role =
                if role_lc == "button" && n.value.as_ref().and_then(|v| v.get("expanded")).is_some() { "disclosure" } else { role_lc.as_str() };
            let has_vis = shapes.iter().skip(modal_start_idx).any(|c| shape_has_visible_affordance(&c.shape, n.clipped_rect, modal_bg, check_role));
            if !has_vis {
                invisible.push(format!("[{name}] invisible resting {} `{}` (`{}`)", n.role, n.widget_id, n.label));
            }
        }
    }

    let mut title_mismatches = Vec::new();
    for (name, txt, sz, fam) in &title_styles {
        if (*sz - 15.0).abs() > 0.5 || !fam.contains("curvebook_bold") {
            title_mismatches.push(format!("[{name}] title `{txt}` uses {sz:.1}pt {fam} (expected 15.0pt curvebook_bold)"));
        }
    }

    let mut all = Vec::new();
    if !invisible.is_empty() {
        all.push(format!("invisible resting controls ({}):\n{}", invisible.len(), invisible.join("\n")));
    }
    if !title_mismatches.is_empty() {
        all.push(format!("modal title style mismatches ({}):\n{}", title_mismatches.len(), title_mismatches.join("\n")));
    }
    if !all.is_empty() {
        return Err(all.join("\n\n"));
    }
    Ok(())
}

#[test]
fn dark_high_contrast_and_german_sanity_sweep() -> TestRes {
    use curvebook_ui_egui::theme::UiThemeMode;

    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;
    let ds_id = SheetId::try_new("ds-xy").map_err(|e| e.to_string())?;

    let configs = [
        ("dark_1280", UiThemeMode::Dark, "en", 1280.0, 800.0),
        ("hc_1280", UiThemeMode::HighContrast, "en", 1280.0, 800.0),
        ("de_960", UiThemeMode::Light, "de", 960.0, 640.0),
    ];

    let mut issues = Vec::new();
    for (cfg, mode, locale, w, h) in configs {
        let mut modals: Vec<(&str, UiApp)> = Vec::new();
        for (name, open_fn) in [
            ("print", &(|a: &mut UiApp| a.open_print_dialog_for(Some(&gs_id))) as &dyn Fn(&mut UiApp)),
            ("export_figure", &|a: &mut UiApp| a.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id)),
            ("exclude_with_reason", &|a: &mut UiApp| {
                a.canvas_dialogs.open_exclude_with_reason(ds_id.clone(), vec![curvebook_tools::GridCellCoord::new(0, 0, 0)]);
            }),
            ("csv_export_all", &|a: &mut UiApp| {
                a.canvas_dialogs.active_dialog =
                    ActiveDialog::CsvExportOptions(curvebook_ui_egui::dialogs_canvas::CsvExportTargetKind::AllDataTables);
            }),
        ] {
            let mut app = base.clone();
            app.theme.mode = mode;
            app.locale = locale.to_owned();
            open_fn(&mut app);
            modals.push((name, app));
        }

        for (name, app) in modals {
            let mut drv = make_shell_driver(app, ViewportMetrics::new(w, h, 1.0));
            let Some(dlg_rect) = drv.state().dialog_rect_pt else {
                issues.push(format!("[{cfg}/{name}] missing dialog_rect_pt"));
                continue;
            };
            let shapes = drv.clipped_shapes();
            let (modal_start_idx, modal_bg) = match find_modal_bg(shapes, dlg_rect) {
                Some((idx, bg)) => (idx, Some(bg)),
                None => (0, None),
            };
            let entries: Vec<_> = drv.frame_meta().entries.clone();
            for n in &entries {
                if !n.enabled || n.z_layer != curvebook_ui_egui::inspect::ZLayer::ModalDialog || !n.clipped_rect.is_positive() {
                    continue;
                }
                let role_lc = n.role.to_ascii_lowercase();
                if !matches!(role_lc.as_str(), "button" | "radio" | "textbox" | "spinbutton" | "combobox" | "tab") {
                    continue;
                }
                if n.label.trim() == "×"
                    || n.widget_id.ends_with(".close")
                    || n.widget_id.contains("help_email")
                    || n.widget_id.contains("method_ref")
                {
                    continue;
                }
                let has_vis = shapes.iter().skip(modal_start_idx).any(|c| shape_has_visible_affordance(&c.shape, n.clipped_rect, modal_bg, &role_lc));
                if !has_vis {
                    issues.push(format!("[{cfg}/{name}] invisible resting {} `{}` (`{}`)", n.role, n.widget_id, n.label));
                }
            }

            // Spot-check hover feedback on Cancel / primary modal buttons in Dark/HC/de.
            let vp = drv.viewport_rect();
            for wid in ["modal.cancel", "modal.ok"] {
                if let Some(btn) = drv.frame_meta().find_by_widget_id(wid).cloned()
                    && btn.enabled
                    && btn.clipped_rect.is_positive()
                    && vp.contains(btn.clipped_rect.center())
                {
                    let _ = drv.hover_at(Pos2::new(1.0, 1.0));
                    let before = shape_fingerprint_in_rect(drv.clipped_shapes(), btn.clipped_rect);
                    if drv.hover_widget_id(wid).is_ok() {
                        let after = shape_fingerprint_in_rect(drv.clipped_shapes(), btn.clipped_rect);
                        if before == after {
                            issues.push(format!("[{cfg}/{name}] `{wid}` had zero hover visual delta"));
                        }
                    }
                }
            }
        }
    }

    if !issues.is_empty() {
        return Err(format!("dark/HC/German sanity issues ({}):\n{}", issues.len(), issues.join("\n")));
    }
    Ok(())
}

#[test]
fn every_next_control_has_a_previous() -> TestRes {
    use std::collections::HashSet;

    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;

    let mut surfaces = canonical_surfaces()?;
    let mut find_app = base.clone();
    curvebook_ui_egui::dispatch_ui_command(&mut find_app, "ui.sheet.find", &json!({}))?.ok_or("unknown command ui.sheet.find")?;
    surfaces.push(("modal_find", find_app));

    let mut bubble_app = base.clone();
    let _ = bubble_app.canvas_dialogs.open_bubble_plot(&doc, &gs_id);
    surfaces.push(("modal_bubble", bubble_app));

    let mut power_app = base;
    power_app.canvas_dialogs.open_power_wizard();
    surfaces.push(("modal_power", power_app));

    let mut missing_prev = Vec::new();
    for (surface, app) in surfaces {
        let drv = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
        let all_ids: HashSet<&str> = drv.frame_meta().entries.iter().map(|e| e.widget_id.as_str()).collect();
        for n in &drv.frame_meta().entries {
            if !n.clipped_rect.is_positive() {
                continue;
            }
            let wid = n.widget_id.as_str();
            let candidate_prevs: Vec<String> = if let Some(prefix) = wid.strip_suffix("_next") {
                vec![format!("{prefix}_prev"), format!("{prefix}_previous"), format!("{prefix}_back")]
            } else if let Some(prefix) = wid.strip_suffix(".next") {
                vec![format!("{prefix}.prev"), format!("{prefix}.previous"), format!("{prefix}.back")]
            } else {
                continue;
            };
            if !candidate_prevs.iter().any(|p| all_ids.contains(p.as_str())) {
                missing_prev.push(format!("[{surface}] `{wid}` (`{}`) has no matching prev/back sibling", n.label));
            }
        }
    }

    if !missing_prev.is_empty() {
        return Err(format!("Next-only controls without Previous ({}):\n{}", missing_prev.len(), missing_prev.join("\n")));
    }
    Ok(())
}

#[test]
fn bundled_examples_live_reactivity_and_zero_preflight_warnings() -> TestRes {
    let mut issues = Vec::new();
    for spec in EXAMPLE_PROJECTS {
        let mut session = match build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject) {
            Ok(s) => s,
            Err(err) => {
                issues.push(format!("[{}] build failed: {err}", spec.slug));
                continue;
            }
        };

        // Find the first editable numeric cell in the primary DataSheet and nudge it by +5%.
        let edit_target = session.document().data_sheets.first().and_then(|ds| {
            let sid = ds.id.clone();
            let data_sets = match &ds.archetype {
                curvebook_doc::TableArchetype::Xy(xy) => &xy.data_sets,
                curvebook_doc::TableArchetype::Column(col) => &col.data_sets,
                curvebook_doc::TableArchetype::Grouped(grp) => &grp.data_sets,
                _ => return None,
            };
            data_sets.first().and_then(|ds_col| {
                ds_col.cells.iter().enumerate().find_map(|(r, row_cells)| {
                    row_cells.first().and_then(|c| {
                        if let curvebook_doc::CellValue::Number(v) = c.value
                            && v.is_finite()
                        {
                            Some((sid.clone(), r, 0usize, 0usize, if v.abs() > 1e-6 { v * 1.05 } else { v + 1.0 }))
                        } else {
                            None
                        }
                    })
                })
            })
        });

        if let Some((sid, row, col, subcol, new_val)) = edit_target
            && let Err(err) =
                session.execute("table.setCell", json!({ "sheet_id": sid.as_str(), "row": row, "col": col, "subcol": subcol, "value": new_val }))
        {
            issues.push(format!("[{}] table.setCell failed: {err}", spec.slug));
            continue;
        }

        for rs in &session.document().result_sheets {
            if rs.status != ResultStatus::UpToDate {
                issues.push(format!("[{}] after live edit, result `{}` status is {:?}", spec.slug, rs.title(), rs.status));
            }
        }
        let scene_ids: Vec<(String, SheetId)> = session
            .document()
            .graph_sheets
            .iter()
            .map(|g| (format!("graph:{}", g.title), g.id.clone()))
            .chain(session.document().layout_sheets.iter().map(|l| (format!("layout:{}", l.title), l.id.clone())))
            .collect();
        for (label, sid) in scene_ids {
            match session.render_sheet_scene(&sid) {
                Ok(scene) => {
                    for w in &scene.warnings {
                        issues.push(format!("[{} / {label}] post-edit scene warning {}: {}", spec.slug, w.code, w.message));
                    }
                    for pf in curvebook_chart::preflight_check_scene(&scene) {
                        if !pf.severity.eq_ignore_ascii_case("info") {
                            issues.push(format!("[{} / {label}] post-edit preflight [{}] {}: {}", spec.slug, pf.severity, pf.code, pf.message));
                        }
                    }
                }
                Err(err) => issues.push(format!("[{} / {label}] post-edit render_sheet_scene failed: {err}", spec.slug)),
            }
        }
    }

    if !issues.is_empty() {
        return Err(format!("bundled example live-reactivity issues ({}):\n{}", issues.len(), issues.join("\n")));
    }
    Ok(())
}

#[test]
fn deterministic_gui_chaos_monkey() -> TestRes {
    use curvebook_ui_egui::theme::UiThemeMode;

    let app = ShellFixture::rich_workspace_app();
    let tokens = curvebook_ui_egui::egui_shell::Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut drv = crate::common::make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1280.0, 800.0, 1.0),
        tokens,
    );

    let sheet_ids = ["ds-xy", "rs-anova", "gs-xy", "ls-fig", "ds-grp"];
    let viewports = [(1280.0, 800.0), (960.0, 640.0), (1440.0, 900.0), (800.0, 600.0)];
    let themes = [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast];

    let mut issues = Vec::new();
    let mut seed: u64 = 0xC0DE_B00Cu64;
    let next_rand = |s: &mut u64| -> usize {
        *s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        usize::try_from((*s >> 33) & 0xFFFF).unwrap_or(0)
    };

    for step in 0..24usize {
        let action = next_rand(&mut seed) % 6;
        match action {
            0 => {
                let sid = sheet_ids[next_rand(&mut seed) % sheet_ids.len()];
                let _ = drv.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": sid }));
                drv.run_settled();
            }
            1 => {
                let (w, h) = viewports[next_rand(&mut seed) % viewports.len()];
                drv.set_viewport(ViewportMetrics::new(w, h, 1.0));
                drv.run_settled();
            }
            2 => {
                let mode = themes[next_rand(&mut seed) % themes.len()];
                drv.state_mut().app.theme.mode = mode;
                let t = curvebook_ui_egui::egui_shell::Tokens::from_theme_spec(&drv.state().app.theme, &drv.state().app.locale);
                drv.set_tokens(t);
                drv.run_settled();
            }
            3 => {
                let doc = drv.state().app.document().clone();
                let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;
                match next_rand(&mut seed) % 3 {
                    0 => drv.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::About,
                    1 => drv.state_mut().app.open_print_dialog_for(Some(&gs_id)),
                    _ => drv.state_mut().app.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id),
                }
                drv.run_settled();
                let _ = drv.press_key("Escape", KeyModifiers::default());
                if drv.state().app.canvas_dialogs.active_dialog != ActiveDialog::None {
                    issues.push(format!("[step {step}] Esc failed to dismiss modal: {:?}", drv.state().app.canvas_dialogs.active_dialog));
                }
            }
            4 => {
                let _ = drv.press_key("Z", KeyModifiers { ctrl: true, ..Default::default() });
            }
            _ => {
                let _ = drv.press_key("Z", KeyModifiers { ctrl: true, shift: true, ..Default::default() });
            }
        }

        if let Some(err) = drv.state().last_intent_error.clone() {
            issues.push(format!("[step {step}] unexpected intent error: {err}"));
            drv.state_mut().last_intent_error = None;
        }
        if drv.state().app.document().active_sheet_id.is_none() {
            issues.push(format!("[step {step}] active_sheet_id became None"));
        }
    }

    if !issues.is_empty() {
        return Err(format!("chaos monkey issues ({}):\n{}", issues.len(), issues.join("\n")));
    }
    Ok(())
}

#[test]
fn vision_qa_capture_pack() -> TestRes {
    use curvebook_engine::ExampleProjectId;
    use curvebook_render::RenderTargetSpec;
    use curvebook_ui_egui::ScreenshotRegionTarget;
    use curvebook_ui_egui::theme::UiThemeMode;

    let out_dir = std::env::var("CURVEBOOK_QA_SCREENSHOT_DIR").ok();
    if let Some(dir) = &out_dir {
        std::fs::create_dir_all(dir).map_err(|e| format!("create_dir_all({dir}): {e}"))?;
    }

    let mut cases: Vec<(&str, UiApp, u32, u32)> = Vec::new();
    cases.push(("01_welcome_light", UiApp::new(), 1280, 800));

    let example_app = |id: ExampleProjectId, pick_graph: bool, pick_result: bool| -> Result<UiApp, String> {
        let mut session = build_example_session_with_mode(id, ExampleOpenMode::CompleteProject).map_err(|e| e.to_string())?;
        let target_sid = if pick_graph {
            session.document().graph_sheets.first().map(|g| g.id.clone())
        } else if pick_result {
            session.document().result_sheets.first().map(|r| r.id.clone())
        } else {
            session.document().layout_sheets.first().map(|l| l.id.clone())
        };
        if let Some(sid) = target_sid {
            let _ = session.execute("sheet.select", json!({ "sheet_id": sid.as_str() }));
        }
        Ok(UiApp::from_session(session))
    };

    cases.push(("02_dose_response_graph", example_app(ExampleProjectId::DoseResponse4pl, true, false)?, 1280, 800));
    cases.push(("03_two_way_anova_result", example_app(ExampleProjectId::TwoWayAnovaInteraction, false, true)?, 1280, 800));
    cases.push(("04_kaplan_meier_graph", example_app(ExampleProjectId::KaplanMeierSurvival, true, false)?, 1280, 800));
    cases.push(("05_contingency_roc_graph", example_app(ExampleProjectId::ContingencyAndRoc, true, false)?, 1280, 800));
    cases.push(("06_publication_layout", example_app(ExampleProjectId::PublicationFigureLayout, false, false)?, 1280, 800));

    let mut split_app = example_app(ExampleProjectId::TwoWayAnovaInteraction, true, false)?;
    curvebook_ui_egui::dispatch_ui_command(&mut split_app, "ui.split.toggle", &json!({}))?.ok_or("unknown command ui.split.toggle")?;
    cases.push(("07_split_view_data_graph", split_app, 1280, 800));

    let mut dark_app = example_app(ExampleProjectId::DoseResponse4pl, true, false)?;
    dark_app.theme.mode = UiThemeMode::Dark;
    cases.push(("08_dark_mode_graph", dark_app, 1280, 800));

    let mut de_app = example_app(ExampleProjectId::OneWayAnovaTukey, true, false)?;
    de_app.locale = "de".to_owned();
    cases.push(("09_german_locale_960", de_app, 960, 640));

    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;

    let mut analyze_app = base.clone();
    curvebook_ui_egui::dispatch_ui_command(&mut analyze_app, "ui.analyze.open", &json!({}))?.ok_or("unknown command ui.analyze.open")?;
    cases.push(("10_modal_analyze_picker", analyze_app, 1280, 800));

    let mut export_app = base.clone();
    export_app.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id);
    cases.push(("11_modal_export_figure", export_app, 1280, 800));

    let mut hc_app = example_app(ExampleProjectId::TwoGroupComparison, true, false)?;
    hc_app.theme.mode = UiThemeMode::HighContrast;
    cases.push(("12_high_contrast_graph", hc_app, 1280, 800));

    let mut mean_lums = std::collections::BTreeMap::<&str, f64>::new();
    let mut prev_png: Option<(&str, Vec<u8>)> = None;
    for (name, mut app, w, h) in cases {
        let (png, rw, rh) = app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: w, height_px: h, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
            .map_err(|e| format!("[{name}] screenshot render failed: {e}"))?;
        if png.is_empty() || rw != w || rh != h {
            return Err(format!("[{name}] unexpected screenshot dimensions ({rw}x{rh}, expected {w}x{h})"));
        }
        let mut dec = png::Decoder::new(std::io::Cursor::new(&png));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
        let mut reader = dec.read_info().map_err(|e| format!("[{name}] PNG decode info: {e}"))?;
        let mut buf = vec![0u8; reader.output_buffer_size().ok_or("png buffer size")?];
        let info = reader.next_frame(&mut buf).map_err(|e| format!("[{name}] PNG decode frame: {e}"))?;
        if info.width != w || info.height != h {
            return Err(format!("[{name}] decoded PNG {}x{} != {w}x{h}", info.width, info.height));
        }
        let (mut sum, mut sum_sq, mut n) = (0.0_f64, 0.0_f64, 0.0_f64);
        for px in buf[..info.buffer_size()].as_chunks::<4>().0.iter().step_by(7) {
            let y = 0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
            sum += y;
            sum_sq += y * y;
            n += 1.0;
        }
        let mean = sum / n.max(1.0);
        let var = (sum_sq / n.max(1.0) - mean * mean).max(0.0);
        if var < 25.0 {
            return Err(format!("[{name}] degenerate near-solid frame (mean={mean:.1}, var={var:.1})"));
        }
        mean_lums.insert(name, mean);
        if let Some((prev_name, prev_bytes)) = &prev_png
            && prev_bytes == &png
        {
            return Err(format!("[{name}] rendered identical PNG bytes to [{prev_name}]"));
        }
        prev_png = Some((name, png.clone()));
        if let Some(dir) = &out_dir {
            let path = std::path::Path::new(dir).join(format!("{name}.png"));
            std::fs::write(&path, &png).map_err(|e| format!("write {}: {e}", path.display()))?;
        }
    }
    let light_lum = mean_lums.get("02_dose_response_graph").copied().ok_or("missing light lum")?;
    let dark_lum = mean_lums.get("08_dark_mode_graph").copied().ok_or("missing dark lum")?;
    if dark_lum >= light_lum - 30.0 {
        return Err(format!("dark mode ({dark_lum:.1}) was not noticeably darker than light mode ({light_lum:.1})"));
    }
    Ok(())
}
