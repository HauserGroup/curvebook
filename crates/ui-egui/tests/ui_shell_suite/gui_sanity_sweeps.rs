//! Compact, data-driven universal GUI sanity sweeps.
//!
//! Instead of hand-writing per-screen tests, each sweep iterates canonical registries
//! (`EXAMPLE_PROJECTS`, `FrameInspectMeta::nodes`) and enforces a universal UX invariant:
//! 1. Every bundled example opens clean (all results `UpToDate`, zero errors, valid frame parity).
//! 2. Every visible enabled button produces a visual paint change when hovered.
//! 3. Hover tooltips never truncate (`ellipsized`) or clip outside the viewport.
//! 4. Visible enabled buttons are not silent dead clicks (clicking changes state or visuals).
#![forbid(unsafe_code)]

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use curvebook_doc::{ResultStatus, SheetId};
use curvebook_engine::{EXAMPLE_PROJECTS, ExampleOpenMode, build_example_session_with_mode};
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::driver::{EguiHumanPathDriver, extract_rendered_text_runs};
use curvebook_ui_egui::interaction::{KeyModifiers, ViewportMetrics};
use egui::epaint::ClippedShape;
use egui::{Pos2, Rect};
use serde_json::json;

use crate::common::{ShellFixture, ShellTestState, TestRes, make_shell_driver};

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

fn doc_content_equal(a: &curvebook_doc::ProjectDocument, b: &curvebook_doc::ProjectDocument) -> bool {
    let mut a_norm = a.clone();
    let mut b_norm = b.clone();
    a_norm.active_sheet_id = None;
    b_norm.active_sheet_id = None;
    a_norm == b_norm
}

#[test]
fn mutating_buttons_are_reverted_by_undo() -> TestRes {
    let mut un_undoable = Vec::new();
    let mut tested_mutations = 0usize;
    for (surface, app) in canonical_surfaces()? {
        let probe_driver = make_shell_driver(app.clone(), ViewportMetrics::new(1280.0, 800.0, 1.0));
        let buttons = collect_visible_enabled_buttons(&probe_driver);
        for (wid, _, is_selected) in buttons {
            if is_selected || wid.contains("undo") || wid.contains("redo") {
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
    // Unresolved i18n keys like `menu.file.open` (3+ lowercase dot segments, excluding .curvebook.d / URLs / decimals)
    if !t.starts_with('.') && !t.contains('@') && !t.contains("curvebook.org") && !t.contains("hausergroup.org") {
        let dot_parts: Vec<&str> = t.split('.').collect();
        if dot_parts.len() >= 3 && dot_parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')) {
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
