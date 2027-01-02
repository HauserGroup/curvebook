use curvebook_doc::{CellCoord, SheetCellRange, SheetId};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::error::UiError;
use crate::workspace_nav::ActiveWorkspacePane;

use super::editors::{InlineEditorTarget, TextFieldEditState};
use super::text_fields::{
    clear_inspector_axis_buffers, ensure_text_field_buffer, handle_text_input, is_info_notes_widget_id, is_multiline_text_widget_id,
    is_text_widget_id, sync_focused_text_field,
};
use super::types::{KeyModifiers, UiEventOutcome, ViewportMetrics};
use super::{cancel_inline_edit, clear_context_menu_state, close_active_modal, commit_inline_edit, execute_engine_value};

fn split_secondary_pane_focused(app: &UiApp) -> bool {
    let focused = app.focus_widget_id.as_deref().unwrap_or("");
    focused.starts_with("secondary.")
        || focused.starts_with("result.sec.")
        || app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary
}

pub(crate) fn resolve_result_sheet_for_shortcut(app: &UiApp, allow_any_split_fallback: bool) -> Option<SheetId> {
    let doc = app.document();
    if app.split.enabled {
        let (prim, sec) = app.split.resolve_pane_sheets(doc);
        let focused = app.focus_widget_id.as_deref().unwrap_or("");
        let sec_focused = split_secondary_pane_focused(app);
        if sec_focused {
            if let Some(id) = sec.as_ref().filter(|id| doc.result_sheet(id).is_some()) {
                return Some(id.clone());
            }
            return allow_any_split_fallback.then(|| prim.filter(|id| doc.result_sheet(id).is_some())).flatten();
        }
        if let Some(id) = prim.as_ref().filter(|id| doc.result_sheet(id).is_some()) {
            return Some(id.clone());
        }
        if doc.active_sheet_id.as_ref().is_some_and(|active| sec.as_ref() == Some(active) && doc.result_sheet(active).is_some()) {
            return doc.active_sheet_id.clone();
        }
        if (focused.starts_with("result.") || allow_any_split_fallback)
            && let Some(id) = sec.as_ref().filter(|id| doc.result_sheet(id).is_some())
        {
            return Some(id.clone());
        }
        return None;
    }
    doc.active_sheet_id.as_ref().filter(|id| doc.result_sheet(id).is_some()).cloned()
}

fn resolve_focused_split_sheet(app: &UiApp) -> Option<SheetId> {
    let doc = app.document();
    let (prim, sec) = app.split.resolve_pane_sheets(doc);
    let use_sec =
        split_secondary_pane_focused(app) || (prim.as_ref() != doc.active_sheet_id.as_ref() && sec.as_ref() == doc.active_sheet_id.as_ref());
    if use_sec { sec } else { prim }
}

pub(crate) fn resolve_data_sheet_for_shortcut(app: &UiApp) -> Option<SheetId> {
    let doc = app.document();
    let candidate = if app.split.enabled { resolve_focused_split_sheet(app) } else { doc.active_sheet_id.clone() };
    candidate.filter(|id| doc.data_sheet(id).is_some())
}

pub(crate) fn resolve_figure_sheet_for_shortcut(app: &UiApp) -> Option<SheetId> {
    let doc = app.document();
    let candidate = if app.split.enabled { resolve_focused_split_sheet(app) } else { doc.active_sheet_id.clone() };
    candidate.filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some())
}

fn copy_figure_sheet_bundle(app: &mut UiApp, sheet_id: &SheetId, _metrics: ViewportMetrics) -> Result<UiEventOutcome, UiError> {
    copy_figure_sheet_bundle_dpi(app, sheet_id, crate::os_integration::FIGURE_CLIPBOARD_DPI)
}

pub(crate) fn copy_figure_sheet_bundle_dpi(app: &mut UiApp, sheet_id: &SheetId, dpi: u16) -> Result<UiEventOutcome, UiError> {
    let effective_dpi = dpi.max(72);
    let bundle = crate::os_integration::ClipboardBundle::from_sheet(app.session(), sheet_id, effective_dpi).map_err(UiError::Clipboard)?;
    let flavors = bundle.available_flavors();
    let pdf_bytes = bundle.pdf_bytes.len();
    let svg_bytes = bundle.svg.len();
    let png_bytes = bundle.png_bytes.len();
    let tiff_bytes = bundle.tiff_bytes.as_ref().map_or(0, Vec::len);
    let emf_bytes = bundle.emf_bytes.as_ref().map_or(0, Vec::len);
    let width_px = bundle.width_px;
    let height_px = bundle.height_px;
    let actual_dpi = bundle.dpi;
    let warnings = bundle.warnings.clone();
    let write_res = app.write_clipboard_bundle(&bundle);
    app.interaction.last_clipboard_text = None;
    app.interaction.last_clipboard_bundle = Some(bundle);

    let mut payload = json!({
        "sheet_id": sheet_id.as_str(),
        "dpi": actual_dpi,
        "width_px": width_px,
        "height_px": height_px,
        "flavors": flavors,
        "pdf_bytes": pdf_bytes,
        "svg_bytes": svg_bytes,
        "png_bytes": png_bytes,
        "tiff_bytes": tiff_bytes,
        "emf_bytes": emf_bytes,
        "warnings": warnings,
        "omits_plain_text_svg": true,
    });

    match write_res {
        Ok(status) => {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert(String::from("os_clipboard"), json!(status));
            }
            let action = if status.available { "clipboard.copied_bundle" } else { "clipboard.copied_bundle_os_unavailable" };
            Ok(UiEventOutcome { handled: true, action: String::from(action), command_id: None, command_result: Some(payload) })
        }
        Err(err) => {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert(String::from("os_clipboard"), json!({ "available": false, "error": err.to_string() }));
            }
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("clipboard.copied_bundle_os_failed"),
                command_id: None,
                command_result: Some(payload),
            })
        }
    }
}

fn try_handle_workspace_copy_shortcut(app: &mut UiApp, metrics: ViewportMetrics) -> Result<Option<UiEventOutcome>, UiError> {
    if app.inline_editor.active || app.nav.welcome.open || app.nav.gallery.open || app.egui_views.launcher_open || app.has_open_modal() {
        return Ok(None);
    }
    if let Some(rs_id) = resolve_result_sheet_for_shortcut(app, false) {
        let outcome = crate::dialogs_canvas::copy_result_table_to_clipboard(app, rs_id.as_str(), false);
        if outcome.handled {
            return Ok(Some(outcome));
        }
    }
    if let Some(fig_id) = resolve_figure_sheet_for_shortcut(app) {
        return copy_figure_sheet_bundle(app, &fig_id, metrics).map(Some);
    }
    Ok(None)
}

fn try_handle_workspace_paste_shortcut(app: &mut UiApp) -> Result<Option<UiEventOutcome>, UiError> {
    if app.nav.welcome.open || app.nav.gallery.open || app.egui_views.launcher_open || app.has_open_modal() {
        return Ok(None);
    }
    let Some(ds_id) = resolve_data_sheet_for_shortcut(app).filter(|id| app.document().data_sheet(id).is_some_and(|ds| !ds.frozen)) else {
        return Ok(None);
    };
    if app.grid.has_discontiguous_selection_for_sheet(&ds_id) {
        return Err(UiError::Engine(curvebook_engine::EngineError::with_code(
            curvebook_doc::ErrorCode::Conflict,
            "Cannot paste into a non-contiguous selection. Select a single cell or contiguous range first.",
        )));
    }
    let Some(clip) = app.read_paste_text()? else {
        return Ok(None);
    };
    let x_anchor = app
        .grid
        .active_x_range_for_sheet(&ds_id)
        .map(|((ar, asub), (xr, xs))| (ar.min(xr), asub.min(xs)))
        .or_else(|| app.grid.active_x_cell_for_sheet(&ds_id));
    if let Some((x_row, x_subcol)) = x_anchor {
        let res = crate::grid_view::paste_text_into_active_x_cell(app, &ds_id, x_row, x_subcol, &clip)?;
        app.shell.grid.refresh_selection_stats(app.session.document());
        return Ok(Some(UiEventOutcome {
            handled: true,
            action: String::from("shortcut:table.paste"),
            command_id: Some(String::from("table.paste")),
            command_result: Some(res),
        }));
    }
    let Some(anchor) = app.grid.paste_anchor_for_sheet(&ds_id) else {
        return Err(UiError::Engine(curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::Conflict, "Select a cell before pasting.")));
    };
    let paste_params = crate::grid_view::build_grid_paste_params(&ds_id, &clip, anchor, &app.locale_preset);
    let res = execute_engine_value(app, "table.paste", paste_params)?;
    app.shell.grid.refresh_selection_stats(app.session.document());
    Ok(Some(UiEventOutcome {
        handled: true,
        action: String::from("shortcut:table.paste"),
        command_id: Some(String::from("table.paste")),
        command_result: Some(res),
    }))
}

fn toggle_exclude_active_grid_cells(app: &mut UiApp) -> Result<Option<UiEventOutcome>, UiError> {
    if app.nav.welcome.open || app.nav.gallery.open || app.egui_views.launcher_open || app.has_open_modal() {
        return Ok(None);
    }
    // Clone only the targeted data sheet, not the whole project document.
    let Some(sid) = resolve_data_sheet_for_shortcut(app) else {
        return Ok(None);
    };
    let doc = app.session.document();
    let Some(ds) = doc.data_sheet(&sid).cloned() else {
        return Ok(None);
    };
    if ds.frozen {
        return Ok(None);
    }
    let coords = app.grid.all_selected_coords(&ds);
    if !coords.is_empty() {
        let all_excluded = coords.iter().all(|c| ds.cell(CellCoord::from(*c)).is_some_and(|cell| cell.excluded));
        let target_excluded = !all_excluded;
        app.grid.tool.pending_intents.clear();
        let _ = app.grid.emit_toggle_exclude_intents(&ds, target_excluded);
        let intents = std::mem::take(&mut app.grid.tool.pending_intents);
        app.execute_atomic_group(|a| {
            for intent in intents {
                a.execute_command(&intent.command_id, intent.params)?;
            }
            Ok::<(), UiError>(())
        })?;
        app.shell.grid.refresh_selection_stats(app.session.document());
        return Ok(Some(UiEventOutcome {
            handled: true,
            action: String::from("shortcut:grid.toggle_exclude"),
            command_id: Some(String::from("table.excludeCells")),
            command_result: Some(json!({ "sheet_id": ds.id.as_str(), "excluded": target_excluded, "count": coords.len() })),
        }));
    }
    if let Some(((ar, asub), (xr, xs))) = app.grid.active_x_range_for_sheet(&ds.id) {
        let (r0, r1) = (ar.min(xr), ar.max(xr));
        let (s0, s1) = (asub.min(xs), asub.max(xs));
        let cur_excl = ds.x_or_time_cell(r0, s0).is_some_and(|c| c.excluded);
        let next_excl = !cur_excl;
        let params = if r0 == r1 && s0 == s1 {
            json!({ "sheet_id": ds.id.as_str(), "target": "x", "excluded": next_excl, "row": r0, "subcol": s0 })
        } else {
            json!({
                "sheet_id": ds.id.as_str(),
                "target": "x",
                "excluded": next_excl,
                "row_start": r0,
                "row_end": r1,
                "subcol_start": s0,
                "subcol_end": s1,
            })
        };
        app.execute_command("table.excludeCells", params)?;
        app.shell.grid.refresh_selection_stats(app.session.document());
        return Ok(Some(UiEventOutcome {
            handled: true,
            action: String::from("shortcut:grid.toggle_exclude_x"),
            command_id: Some(String::from("table.excludeCells")),
            command_result: Some(
                json!({ "sheet_id": ds.id.as_str(), "excluded": next_excl, "row_start": r0, "row_end": r1, "subcol_start": s0, "subcol_end": s1 }),
            ),
        }));
    }
    if let Some(c) = app.grid.active_cell_for_sheet(&ds.id) {
        let cur_excl = ds.cell(CellCoord::from(c)).is_some_and(|cell| cell.excluded);
        let next_excl = !cur_excl;
        let single = SheetCellRange::new(CellCoord::from(c), CellCoord::from(c));
        app.execute_command("table.excludeCells", json!({ "sheet_id": ds.id.as_str(), "excluded": next_excl, "range": single }))?;
        app.shell.grid.refresh_selection_stats(app.session.document());
        return Ok(Some(UiEventOutcome {
            handled: true,
            action: String::from("shortcut:grid.toggle_exclude"),
            command_id: Some(String::from("table.excludeCells")),
            command_result: Some(json!({ "sheet_id": ds.id.as_str(), "excluded": next_excl })),
        }));
    }
    Ok(None)
}

pub(crate) fn handle_key_down(app: &mut UiApp, metrics: ViewportMetrics, key: &str, modifiers: KeyModifiers) -> Result<UiEventOutcome, UiError> {
    let trimmed = key.trim();
    let is_space = key == " " || trimmed.eq_ignore_ascii_case("space");
    let modal_open = app.has_open_modal();

    if !modal_open && app.inline_editor.active {
        if (modifiers.meta || modifiers.ctrl) && !modifiers.shift && !modifiers.alt && trimmed.eq_ignore_ascii_case("v") {
            if let Some(clip) = app.read_paste_text()? {
                app.inline_editor.insert_text(&clip);
                if matches!(app.inline_editor.target, Some(InlineEditorTarget::GridCell { .. } | InlineEditorTarget::GridXCell { .. })) {
                    app.grid.tool.editing_buffer = Some(app.inline_editor.buffer.clone());
                }
            }
            return Ok(UiEventOutcome { handled: true, action: String::from("inline_edit.paste"), ..Default::default() });
        }
        if !modifiers.meta && !modifiers.ctrl {
            return handle_inline_editor_key(app, metrics, trimmed, modifiers);
        }
    }

    if !modal_open
        && app.grid.formula_bar.active
        && app.focus_widget_id.as_deref() == Some("formula_bar.input")
        && !modifiers.ctrl
        && !modifiers.meta
        && !modifiers.alt
    {
        if trimmed.eq_ignore_ascii_case("tab") {
            let accepted = app.shell.grid.formula_bar.accept_completion(app.session.document());
            return Ok(UiEventOutcome {
                handled: true,
                action: String::from("formula_bar.tab_complete"),
                command_result: Some(json!({ "completion_accepted": accepted, "input": app.grid.formula_bar.input })),
                ..Default::default()
            });
        }
        if let Some(out) = handle_textbox_key(app, metrics, "formula_bar.input", key, modifiers)? {
            return Ok(out);
        }
    }

    if modal_open {
        return handle_modal_key_down(app, metrics, key, trimmed, is_space, modifiers);
    }

    // Typing-scope arbitration: while an on-canvas inline text session is active, suppress all
    // single-key, grid, and app-level shortcuts so typing and formatting chords go exclusively to
    // the inline text editor.
    if crate::egui_shell::inspect_bridge::is_inline_canvas_text_editing(&app.egui_views) {
        return Ok(UiEventOutcome { handled: true, action: String::from("inline_canvas_text.typing_scope"), ..Default::default() });
    }

    let text_focused = app.focus_widget_id.as_deref().is_some_and(is_text_widget_id);

    if let Some(fid) = app.focus_widget_id.clone()
        && is_text_widget_id(&fid)
        && let Some(out) = handle_textbox_key(app, metrics, &fid, key, modifiers)?
    {
        return Ok(out);
    }

    if matches!(trimmed, "Escape" | "Esc") {
        clear_context_menu_state(app);
        {
            app.egui_views.top_chrome.overflow_menu_open = false;
        }
        if app.interaction.open_menu.take().is_some() {
            return Ok(UiEventOutcome { handled: true, action: String::from("popup.dismissed"), ..Default::default() });
        }
        if app.nav.welcome.open {
            app.nav.welcome.open = false;
            return Ok(UiEventOutcome { handled: true, action: String::from("welcome.dismissed"), ..Default::default() });
        }
        if app.nav.gallery.open {
            app.nav.gallery.open = false;
            return Ok(UiEventOutcome { handled: true, action: String::from("gallery.dismissed"), ..Default::default() });
        }
    }

    let grid_nav_key =
        matches!(trimmed, "ArrowUp" | "Up" | "ArrowDown" | "Down" | "ArrowLeft" | "Left" | "ArrowRight" | "Right" | "Delete" | "Backspace")
            || (matches!(trimmed, "Enter" | "Return")
                && app.nav.active_pane == ActiveWorkspacePane::MainCanvasOrGrid
                && app.focus_widget_id.as_deref().is_none_or(|f| f.starts_with("grid.") || f.starts_with("secondary.grid.")));
    if grid_nav_key
        && !modifiers.alt
        && !app.nav.welcome.open
        && !app.nav.gallery.open
        && !app.egui_views.launcher_open
        && app.nav.active_pane == ActiveWorkspacePane::MainCanvasOrGrid
        && app.interaction.open_menu.is_none()
        && !text_focused
        && resolve_data_sheet_for_shortcut(app).is_some()
    {
        let outcome = crate::grid_view::handle_grid_key_down(app, trimmed, modifiers).map_err(UiError::InvalidParam)?;
        if outcome.handled {
            return Ok(outcome);
        }
    }

    let stage_hidden = app.nav.welcome.open || app.nav.gallery.open || app.egui_views.launcher_open;
    let on_result_sheet = resolve_result_sheet_for_shortcut(app, true).is_some();
    for candidate in build_shortcut_candidates(trimmed, modifiers) {
        let Some(matched) = app.shortcuts.handle_key_combo_for_context(&candidate, on_result_sheet) else {
            continue;
        };
        if stage_hidden && crate::menus::tooltips::command_requires_visible_stage(matched.command_id.as_str()) {
            continue;
        }
        match matched.command_id.as_str() {
            "ui.navigator.toggle" if text_focused && app.shortcuts.active_combo("ui.navigator.toggle") == Some("Cmd+B") => {
                // I2.2: Cmd/Ctrl+B belongs to text styling whenever a text field has focus.
                continue;
            }
            "table.excludeCells" => {
                // A rebound exclude shortcut acts only on a grid selection and never while a text field
                // has focus; otherwise skip this candidate and keep trying the others (`R0.36`).
                if !text_focused && !stage_hidden {
                    if app.inline_editor.active {
                        let _ = cancel_inline_edit(app);
                    }
                    if let Some(out) = toggle_exclude_active_grid_cells(app)? {
                        return Ok(out);
                    }
                }
                continue;
            }
            "edit.copy" => {
                if !text_focused && !stage_hidden {
                    if app.inline_editor.active {
                        let _ = cancel_inline_edit(app);
                    }
                    if let Some(out) = try_handle_workspace_copy_shortcut(app, metrics)? {
                        return Ok(out);
                    }
                }
                continue;
            }
            "edit.cut" | "file.save_as" => continue,
            "edit.paste" => {
                if !text_focused && !stage_hidden {
                    if app.inline_editor.active {
                        let _ = cancel_inline_edit(app);
                    }
                    if let Some(out) = try_handle_workspace_paste_shortcut(app)? {
                        return Ok(out);
                    }
                }
                continue;
            }
            "table.paste" => {
                if !text_focused
                    && !stage_hidden
                    && !app.has_open_modal()
                    && let Some(target_id) =
                        resolve_data_sheet_for_shortcut(app).filter(|id| app.document().data_sheet(id).is_some_and(|ds| !ds.frozen))
                {
                    if app.inline_editor.active {
                        let _ = cancel_inline_edit(app);
                    }
                    let res = crate::control_io::host_routing::open_host_dialog(
                        app,
                        crate::control_io::host_routing::HostDialogOpener::ImportWizardPaste,
                        Some(target_id.as_str()),
                        None,
                    )
                    .map_err(UiError::DialogBlocked)?;
                    return Ok(UiEventOutcome {
                        handled: true,
                        action: String::from("shortcut:table.paste"),
                        command_id: Some(String::from("table.paste")),
                        command_result: Some(res),
                    });
                }
                continue;
            }
            _ => {}
        }
        if app.inline_editor.active {
            let _ = cancel_inline_edit(app);
        }
        if let Some(exec) = app.handle_key_combo_for_context(&candidate, on_result_sheet)? {
            if matches!(exec.command_id.as_str(), "edit.undo" | "edit.redo" | "sheet.select") {
                clear_inspector_axis_buffers(app);
            }
            return Ok(UiEventOutcome {
                handled: true,
                action: format!("shortcut:{}", exec.command_id),
                command_id: Some(exec.command_id),
                command_result: Some(exec.result),
            });
        }
    }

    if secondary_ctrl_y_redo_allowed_for_os(cfg!(target_os = "macos"), app, text_focused, modifiers, trimmed) {
        if app.inline_editor.active {
            let _ = cancel_inline_edit(app);
        }
        let outcome = app.execute_typed(curvebook_engine::EngineCommand::EditRedo(curvebook_engine::cmd::edit::EmptyEditParams {}))?;
        clear_inspector_axis_buffers(app);
        let result = serde_json::to_value(outcome)?;
        return Ok(UiEventOutcome {
            handled: true,
            action: String::from("shortcut:edit.redo"),
            command_id: Some(String::from("edit.redo")),
            command_result: Some(result),
        });
    }

    Ok(UiEventOutcome { handled: false, action: String::from("key_down_unhandled"), ..Default::default() })
}

pub(crate) fn secondary_ctrl_y_redo_allowed_for_os(is_macos: bool, app: &UiApp, text_focused: bool, modifiers: KeyModifiers, key: &str) -> bool {
    if is_macos
        || text_focused
        || app.nav.welcome.open
        || app.nav.gallery.open
        || app.egui_views.launcher_open
        || app.has_open_modal()
        || !modifiers.ctrl
        || modifiers.meta
        || modifiers.alt
        || modifiers.shift
        || !key.eq_ignore_ascii_case("y")
    {
        return false;
    }
    if app.shortcuts.active_combo("edit.redo") != Some("Cmd+Shift+Z") {
        return false;
    }
    let on_result = resolve_result_sheet_for_shortcut(app, true).is_some();
    app.shortcuts.handle_key_combo_for_context("Ctrl+Y", on_result).is_none()
        && app.shortcuts.handle_key_combo_for_context("Cmd+Y", on_result).is_none()
}

fn handle_modal_key_down(
    app: &mut UiApp,
    metrics: ViewportMetrics,
    raw_key: &str,
    trimmed: &str,
    is_space: bool,
    modifiers: KeyModifiers,
) -> Result<UiEventOutcome, UiError> {
    if matches!(trimmed, "Escape" | "Esc") {
        clear_context_menu_state(app);
        if app.interaction.open_menu.take().is_some() {
            return Ok(UiEventOutcome { handled: true, action: String::from("popup.dismissed"), ..Default::default() });
        }
        close_active_modal(app);
        return Ok(UiEventOutcome { handled: true, action: String::from("dialog.cancelled"), ..Default::default() });
    }

    if trimmed.eq_ignore_ascii_case("tab") && !modifiers.ctrl && !modifiers.meta && !modifiers.alt {
        let _ = modifiers;
        return Ok(UiEventOutcome { handled: true, action: String::from("modal.tab_contained"), ..Default::default() });
    }

    if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette)
        && !modifiers.ctrl
        && !modifiers.meta
        && !modifiers.alt
        && matches!(trimmed, "ArrowUp" | "Up" | "ArrowDown" | "Down")
    {
        let count = app.canvas_dialogs.command_palette.matches_for_session(app.session()).len();
        if count > 0 {
            let cur = app.canvas_dialogs.command_palette.selected_index.min(count - 1);
            app.canvas_dialogs.command_palette.selected_index =
                if matches!(trimmed, "ArrowUp" | "Up") { if cur == 0 { count - 1 } else { cur - 1 } } else { (cur + 1) % count };
        }
        return Ok(UiEventOutcome { handled: true, action: String::from("palette.navigate"), ..Default::default() });
    }

    if let Some(fid) = app.focus_widget_id.clone()
        && is_text_widget_id(&fid)
        && let Some(out) = handle_textbox_key(app, metrics, &fid, raw_key, modifiers)?
    {
        return Ok(out);
    }

    if !modifiers.alt && matches!(trimmed, "Enter" | "Return") {
        let out = crate::control_io::host_routing::commit_active_modal_dialog(app).map_err(UiError::DialogBlocked)?;
        if app.canvas_dialogs.active_dialog == ActiveDialog::None {
            clear_context_menu_state(app);
        }
        return Ok(UiEventOutcome {
            handled: out.handled,
            action: String::from("dialog.confirmed"),
            command_id: out.command_id,
            command_result: out.command_result,
        });
    }

    let _ = is_space;

    Ok(UiEventOutcome { handled: false, action: String::from("modal.key_blocked"), ..Default::default() })
}

fn handle_inline_editor_key(app: &mut UiApp, metrics: ViewportMetrics, key: &str, modifiers: KeyModifiers) -> Result<UiEventOutcome, UiError> {
    match key {
        "Enter" | "Return" => commit_inline_edit(app),
        "Escape" | "Esc" => Ok(cancel_inline_edit(app)),
        "Backspace" => {
            app.inline_editor.backspace();
            if matches!(app.inline_editor.target, Some(InlineEditorTarget::GridCell { .. } | InlineEditorTarget::GridXCell { .. })) {
                app.grid.tool.editing_buffer = Some(app.inline_editor.buffer.clone());
            }
            Ok(UiEventOutcome { handled: true, action: String::from("inline_edit.backspace"), ..Default::default() })
        }
        _ if !modifiers.ctrl && !modifiers.meta && !modifiers.alt && key.chars().count() == 1 => Ok(handle_text_input(app, metrics, key)),
        _ => Ok(UiEventOutcome { handled: false, action: String::from("key_down_unhandled"), ..Default::default() }),
    }
}

fn handle_textbox_key(
    app: &mut UiApp,
    metrics: ViewportMetrics,
    fid: &str,
    key: &str,
    modifiers: KeyModifiers,
) -> Result<Option<UiEventOutcome>, UiError> {
    if matches!(fid, "formula_bar.input" | "mv_formula.name.input") && !modifiers.ctrl && !modifiers.meta && !modifiers.alt {
        if matches!(key, "Enter" | "Return") && fid == "formula_bar.input" {
            let res = crate::grid_view::commit_formula_bar(app)?;
            return Ok(Some(UiEventOutcome {
                handled: true,
                action: String::from("formula_bar.committed"),
                command_result: Some(res),
                ..Default::default()
            }));
        }
        if fid == "formula_bar.input" && matches!(key, "Escape" | "Esc") {
            crate::grid_view::cancel_formula_bar(app);
            return Ok(Some(UiEventOutcome { handled: true, action: String::from("formula_bar.cancelled"), ..Default::default() }));
        }
    }
    ensure_text_field_buffer(app, fid, "");
    if !modifiers.ctrl && !modifiers.meta && !modifiers.alt && matches!(key, "Enter" | "Return") && is_multiline_text_widget_id(fid) {
        if let Some(b) = app.interaction.text_field_buffers.get_mut(fid) {
            b.insert_text("\n");
        }
        sync_focused_text_field(app, fid);
        return Ok(Some(UiEventOutcome { handled: true, action: format!("textbox.newline:{fid}"), ..Default::default() }));
    }
    if (modifiers.ctrl || modifiers.meta)
        && !modifiers.alt
        && matches!(key, "Enter" | "Return")
        && !app.has_open_modal()
        && is_info_notes_widget_id(fid)
    {
        sync_focused_text_field(app, fid);
        return Ok(Some(UiEventOutcome { handled: true, action: String::from("info_notes.committed"), ..Default::default() }));
    }
    if (modifiers.ctrl || modifiers.meta) && key.eq_ignore_ascii_case("a") {
        if let Some(b) = app.interaction.text_field_buffers.get_mut(fid) {
            b.select_all();
        }
        return Ok(Some(UiEventOutcome { handled: true, action: String::from("textbox.select_all"), ..Default::default() }));
    }
    if (modifiers.ctrl || modifiers.meta) && key.eq_ignore_ascii_case("c") {
        if let Some(sel) = app.interaction.text_field_buffers.get(fid).and_then(TextFieldEditState::copy_selection) {
            app.interaction.last_clipboard_text = Some(sel.clone());
            let _ = app.write_clipboard_text(&sel);
        }
        return Ok(Some(UiEventOutcome { handled: true, action: String::from("textbox.copy"), ..Default::default() }));
    }
    if (modifiers.ctrl || modifiers.meta) && key.eq_ignore_ascii_case("x") {
        if let Some(sel) = app.interaction.text_field_buffers.get_mut(fid).and_then(TextFieldEditState::cut_selection) {
            app.interaction.last_clipboard_text = Some(sel.clone());
            let _ = app.write_clipboard_text(&sel);
            sync_focused_text_field(app, fid);
        }
        return Ok(Some(UiEventOutcome { handled: true, action: String::from("textbox.cut"), ..Default::default() }));
    }
    if (modifiers.ctrl || modifiers.meta) && key.eq_ignore_ascii_case("v") {
        if let Some(clip) = app.read_paste_text()? {
            if let Some(b) = app.interaction.text_field_buffers.get_mut(fid) {
                b.insert_text(&clip);
            }
            sync_focused_text_field(app, fid);
        }
        return Ok(Some(UiEventOutcome { handled: true, action: String::from("textbox.paste"), ..Default::default() }));
    }
    let handled = match key {
        "Backspace" => {
            if let Some(b) = app.interaction.text_field_buffers.get_mut(fid) {
                b.backspace();
            }
            sync_focused_text_field(app, fid);
            true
        }
        "Delete" => {
            if let Some(b) = app.interaction.text_field_buffers.get_mut(fid) {
                b.delete_forward();
            }
            sync_focused_text_field(app, fid);
            true
        }
        "ArrowLeft" | "Left" => {
            if let Some(b) = app.interaction.text_field_buffers.get_mut(fid) {
                b.move_left(modifiers.shift);
            }
            true
        }
        "ArrowRight" | "Right" => {
            if let Some(b) = app.interaction.text_field_buffers.get_mut(fid) {
                b.move_right(modifiers.shift);
            }
            true
        }
        _ if !modifiers.ctrl && !modifiers.meta && !modifiers.alt && key.chars().count() == 1 => {
            return Ok(Some(handle_text_input(app, metrics, key)));
        }
        _ => false,
    };
    Ok(handled.then(|| UiEventOutcome { handled: true, action: format!("textbox.key:{key}"), ..Default::default() }))
}

/// Build the ordered list of canonical shortcut strings for `(key, modifiers)`, including the
/// `Ctrl`-to-`Cmd` fallback candidate when `ctrl` is pressed without `meta`.
///
/// Modifier order is deterministic (`Cmd`, `Ctrl`, `Alt`, `Shift`, `key`). Returns an empty vector
/// when `key` is empty.
#[must_use]
pub fn build_shortcut_candidates(key: &str, modifiers: KeyModifiers) -> Vec<String> {
    if key.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(2);
    let build = |use_cmd_for_ctrl: bool| -> String {
        let mut parts = Vec::with_capacity(5);
        if modifiers.meta || (use_cmd_for_ctrl && modifiers.ctrl) {
            parts.push("Cmd");
        }
        if modifiers.ctrl && !(use_cmd_for_ctrl && !modifiers.meta) {
            parts.push("Ctrl");
        }
        if modifiers.alt {
            parts.push("Alt");
        }
        if modifiers.shift {
            parts.push("Shift");
        }
        parts.push(key);
        parts.join("+")
    };
    out.push(build(false));
    if modifiers.ctrl && !modifiers.meta {
        out.push(build(true));
    }
    if (modifiers.meta || modifiers.ctrl) && key == "+" {
        let mut eq_parts = Vec::with_capacity(5);
        if modifiers.meta {
            eq_parts.push("Cmd");
        }
        if modifiers.ctrl {
            eq_parts.push("Ctrl");
        }
        if modifiers.alt {
            eq_parts.push("Alt");
        }
        eq_parts.push("=");
        out.push(eq_parts.join("+"));
        if modifiers.ctrl && !modifiers.meta {
            let mut cmd_eq = Vec::with_capacity(3);
            cmd_eq.push("Cmd");
            if modifiers.alt {
                cmd_eq.push("Alt");
            }
            cmd_eq.push("=");
            out.push(cmd_eq.join("+"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, SheetId, TableArchetype};
    use curvebook_engine::Session;
    use curvebook_tools::GridCellCoord;

    use super::{KeyModifiers, ViewportMetrics, handle_key_down};
    use crate::{StubPlatformClipboardAdapter, UiApp};

    /// The stand-in clipboard starts empty, so a paste uses `last_clipboard_text`, never the clipboard of the computer.
    fn app_with_own_clipboard(doc: curvebook_doc::ProjectDocument) -> UiApp {
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.set_clipboard_adapter(std::sync::Arc::new(StubPlatformClipboardAdapter::new()));
        app
    }

    fn two_sheet_split_app() -> UiApp {
        let mut t1 = ColumnTable::new(ColumnDesignHint::default(), 1, 2).unwrap();
        t1.data_sets[0].cells[0][0] = Cell::number(10.0);
        let mut t2 = ColumnTable::new(ColumnDesignHint::default(), 1, 2).unwrap();
        t2.data_sets[0].cells[0][0] = Cell::number(20.0);
        let ds1 = DataSheet::new("ds-primary", "Primary", TableArchetype::Column(t1)).unwrap();
        let ds2 = DataSheet::new("ds-secondary", "Secondary", TableArchetype::Column(t2)).unwrap();
        let mut doc = curvebook_doc::ProjectDocument::new("split-test").unwrap();
        doc.data_sheets = vec![ds1, ds2];
        doc.active_sheet_id = Some(SheetId::from("ds-primary"));
        let mut app = app_with_own_clipboard(doc);
        app.split.enabled = true;
        app.split.primary_sheet_id = Some(SheetId::from("ds-primary"));
        app.split.secondary_sheet_id = Some(SheetId::from("ds-secondary"));
        app.focus_widget_id = Some(String::from("secondary.grid.cell.0.0.0"));
        app.grid.set_selected_coords_for_sheet(&SheetId::from("ds-secondary"), vec![GridCellCoord::new(0, 0, 0)]);
        app
    }

    fn first_cell(app: &UiApp, sid: &str) -> Cell {
        let ds = app.document().data_sheet(&SheetId::from(sid)).unwrap();
        let TableArchetype::Column(t) = &ds.archetype else { panic!("expected column table") };
        t.data_sets[0].cells[0][0].clone()
    }

    #[test]
    fn split_pane_paste_and_toggle_exclude_target_secondary_sheet_and_respect_freeze() {
        let mut app = two_sheet_split_app();
        app.interaction.last_clipboard_text = Some(String::from("99.5"));
        let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

        // Paste into focused secondary pane targets ds-secondary, not ds-primary.
        let out = handle_key_down(&mut app, metrics, "v", KeyModifiers { meta: true, ..Default::default() }).unwrap();
        assert!(out.handled);
        assert_eq!(first_cell(&app, "ds-primary").active_number(), Some(10.0));
        assert_eq!(first_cell(&app, "ds-secondary").active_number(), Some(99.5));

        // Cmd+E toggles exclusion on secondary sheet.
        let out_e = handle_key_down(&mut app, metrics, "e", KeyModifiers { meta: true, ..Default::default() }).unwrap();
        assert!(out_e.handled);
        assert!(!first_cell(&app, "ds-primary").excluded);
        assert!(first_cell(&app, "ds-secondary").excluded);

        // If secondary sheet is frozen, paste must NOT fall back to mutating the primary sheet.
        let mut doc = app.document().clone();
        doc.data_sheets[1].frozen = true;
        let mut frozen_app = app_with_own_clipboard(doc);
        frozen_app.split.enabled = true;
        frozen_app.split.primary_sheet_id = Some(SheetId::from("ds-primary"));
        frozen_app.split.secondary_sheet_id = Some(SheetId::from("ds-secondary"));
        frozen_app.focus_widget_id = Some(String::from("secondary.grid.cell.0.0.0"));
        frozen_app.grid.tool.select_single(GridCellCoord::new(0, 0, 0));
        frozen_app.interaction.last_clipboard_text = Some(String::from("777.0"));
        let _ = handle_key_down(&mut frozen_app, metrics, "v", KeyModifiers { meta: true, ..Default::default() });
        assert_eq!(first_cell(&frozen_app, "ds-primary").active_number(), Some(10.0));
    }

    #[test]
    fn rebound_copy_and_exclude_shortcuts_follow_shortcut_registry() {
        let mut app = two_sheet_split_app();
        app.split.enabled = false;
        app.focus_widget_id = Some(String::from("grid.cell.0.0.0"));
        app.grid.set_selected_coords_for_sheet(&SheetId::from("ds-primary"), vec![GridCellCoord::new(0, 0, 0)]);
        let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

        // Rebind table.excludeCells away from Cmd+E -> Cmd+E must no longer toggle exclusion.
        app.shortcuts.set_shortcut("table.excludeCells", "Cmd+Alt+F9").unwrap();
        let _ = handle_key_down(&mut app, metrics, "e", KeyModifiers { meta: true, ..Default::default() });
        assert!(!first_cell(&app, "ds-primary").excluded);

        // Rebind edit.copy away from Cmd+C -> Cmd+C must no longer overwrite clipboard.
        app.shortcuts.set_shortcut("edit.copy", "Cmd+Alt+F10").unwrap();
        app.interaction.last_clipboard_text = Some(String::from("SENTINEL"));
        let _ = handle_key_down(&mut app, metrics, "c", KeyModifiers { meta: true, ..Default::default() });
        assert_eq!(app.interaction.last_clipboard_text.as_deref(), Some("SENTINEL"));
    }

    #[test]
    fn f22_interaction_keyboard_respects_overlays_pane_focus_and_split_slot() {
        use super::{ActiveDialog, ActiveWorkspacePane, handle_text_input, resolve_data_sheet_for_shortcut};
        let mut app = two_sheet_split_app();
        app.focus_widget_id = None;
        app.egui_views.center_stage.focused_split_pane = crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
        let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

        // Focused Secondary split pane resolves ds-secondary even without `focus_widget_id = "secondary.*"`.
        assert_eq!(resolve_data_sheet_for_shortcut(&app), Some(SheetId::from("ds-secondary")));
        let out_e = handle_key_down(&mut app, metrics, "e", KeyModifiers { meta: true, ..Default::default() }).unwrap();
        assert!(out_e.handled);
        assert!(first_cell(&app, "ds-secondary").excluded);
        assert!(!first_cell(&app, "ds-primary").excluded);

        // Welcome / Gallery / Launcher overlays block exclude, delete, text input, and table.paste.
        app.egui_views.launcher_open = true;
        let _ = handle_key_down(&mut app, metrics, "e", KeyModifiers { meta: true, ..Default::default() });
        assert!(first_cell(&app, "ds-secondary").excluded, "F22: launcher_open must block Cmd+E");
        let _ = handle_key_down(&mut app, metrics, "Delete", KeyModifiers::default());
        assert_eq!(first_cell(&app, "ds-secondary").value, curvebook_doc::CellValue::Number(20.0), "F22: launcher_open must block Delete");
        let txt_out = handle_text_input(&mut app, metrics, "55");
        assert!(!txt_out.handled, "F22: launcher_open must block grid text input");
        app.egui_views.launcher_open = false;

        // Navigator pane focus must block grid Delete from mutating a hidden/unfocused cell.
        app.nav.active_pane = ActiveWorkspacePane::Navigator;
        let _ = handle_key_down(&mut app, metrics, "Delete", KeyModifiers::default());
        assert_eq!(first_cell(&app, "ds-secondary").value, curvebook_doc::CellValue::Number(20.0), "F22: Navigator focus must block grid Delete");
        app.nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;

        // table.paste shortcut on a non-DataSheet (or Welcome overlay) must NOT open ImportWizard against a hidden table.
        app.shortcuts.set_shortcut("table.paste", "Cmd+Alt+V").unwrap();
        app.nav.welcome.open = true;
        let paste_welcome = handle_key_down(&mut app, metrics, "v", KeyModifiers { meta: true, alt: true, ..Default::default() }).unwrap();
        assert!(!paste_welcome.handled && matches!(app.canvas_dialogs.active_dialog, ActiveDialog::None));
    }

    #[test]
    fn f34_split_secondary_delete_clears_only_focused_secondary_sheet() {
        let mut app = two_sheet_split_app();
        app.focus_widget_id = None;
        app.egui_views.center_stage.focused_split_pane = crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
        // Primary `ds-primary` is doc.active_sheet_id (10.0); Secondary `ds-secondary` is focused and selected (20.0).
        assert_eq!(app.document().active_sheet_id, Some(SheetId::from("ds-primary")));
        let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

        let out = handle_key_down(&mut app, metrics, "Delete", KeyModifiers::default()).unwrap();
        assert!(out.handled, "F34: Delete must execute on focused Secondary sheet");
        assert_eq!(
            first_cell(&app, "ds-primary").value,
            curvebook_doc::CellValue::Number(10.0),
            "F34: Delete on focused Secondary must NEVER clear unfocused Primary"
        );
        assert_eq!(
            first_cell(&app, "ds-secondary").value,
            curvebook_doc::CellValue::Empty,
            "F34: Delete on focused Secondary must clear Secondary's selected cell"
        );

        // Now put selection ONLY on unfocused Primary while Secondary stays focused: Delete MUST NOT clear Primary!
        let mut app2 = two_sheet_split_app();
        app2.focus_widget_id = None;
        app2.egui_views.center_stage.focused_split_pane = crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
        app2.grid.select_single_for_sheet(&SheetId::from("ds-primary"), GridCellCoord::new(0, 0, 0));
        let _ = handle_key_down(&mut app2, metrics, "Delete", KeyModifiers::default()).unwrap();
        assert_eq!(
            first_cell(&app2, "ds-primary").value,
            curvebook_doc::CellValue::Number(10.0),
            "F34: Delete with Secondary focused and selection on Primary must NOT clear Primary"
        );
        assert_eq!(
            first_cell(&app2, "ds-secondary").value,
            curvebook_doc::CellValue::Number(20.0),
            "F34: Delete with no selection on Secondary must leave Secondary untouched"
        );
    }
}
