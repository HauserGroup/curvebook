#![forbid(unsafe_code)]

//! Desktop host clipboard cut/copy/paste and figure pasteboard integration.

use curvebook_doc::{SheetId, SheetSection, TableArchetype, XColumnMode};
use curvebook_ui_egui::control_io::host_routing::resolve_renderable_sheet_id;
use curvebook_ui_egui::egui_shell::{PendingUiIntents, UiIntent};
use curvebook_ui_egui::grid_view::{parse_grid_scalar_value, plan_x_column_paste};
use curvebook_ui_egui::interaction::InlineEditorTarget;
use curvebook_ui_egui::{ClipboardBundle, FIGURE_CLIPBOARD_DPI, GridCellCoord, OsAdapterStatus, UiOsError};
use serde_json::{Value, json};

use super::DesktopHostError;
use super::runtime::DesktopHostRuntime;
use super::session::DesktopWindowSession;
use super::types::{DesktopEventOutcome, DesktopWindowId};

fn isolated_clipboard_status() -> Result<OsAdapterStatus, UiOsError> {
    Ok(OsAdapterStatus::unavailable("os-pasteboard", "OS clipboard access is isolated in human-path-only mode"))
}

fn clipboard_bundle_meta_json(sheet_id: &SheetId, bundle: &ClipboardBundle) -> serde_json::Map<String, Value> {
    let mut meta = serde_json::Map::new();
    meta.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
    meta.insert(String::from("dpi"), json!(bundle.dpi));
    meta.insert(String::from("width_px"), json!(bundle.width_px));
    meta.insert(String::from("height_px"), json!(bundle.height_px));
    meta.insert(String::from("flavors"), json!(bundle.available_flavors()));
    meta.insert(String::from("pdf_bytes"), json!(bundle.pdf_bytes.len()));
    meta.insert(String::from("svg_bytes"), json!(bundle.svg.len()));
    meta.insert(String::from("png_bytes"), json!(bundle.png_bytes.len()));
    meta.insert(String::from("tiff_bytes"), json!(bundle.tiff_bytes.as_ref().map_or(0, Vec::len)));
    meta.insert(String::from("emf_bytes"), json!(bundle.emf_bytes.as_ref().map_or(0, Vec::len)));
    meta.insert(String::from("omits_plain_text_svg"), json!(true));
    meta
}

impl DesktopHostRuntime {
    /// Open the native file dialog for selecting an external `.curvebook` / `.cbtemplate` donor file
    /// and load its read-only donor metadata into the target modal (`R34.3`).
    ///
    /// Open the native file picker for an external donor project and return the validated path,
    /// without blocking to parse the donor document synchronously (`CB-1524`).
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if the window is unknown, the file picker fails, or the chosen path violates host confinement.
    pub fn pick_donor_file_path(&self, window_id: DesktopWindowId) -> Result<Option<String>, DesktopHostError> {
        let Some(adapter) = self.file_dialog_adapter.as_ref().map(std::sync::Arc::clone) else {
            return Ok(None);
        };
        let mut req = super::file_ops::file_dialog_req(
            "ui.donor.browse",
            super::NativeFileDialogKind::OpenFile,
            "CurveBook Projects & Templates (.curvebook, .cbtemplate)",
            &["curvebook", "cbtemplate"],
            None,
        );
        self.apply_remembered_dialog_dir(&mut req);
        let Some(chosen) = adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? else {
            return Ok(None);
        };
        let validated = self.validate_host_path_for_window(Some(window_id), &chosen)?;
        Ok(Some(validated.to_string_lossy().into_owned()))
    }

    /// Open the native file picker for an external donor project and synchronously commit the load.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if the window is unknown, the file picker fails, or the chosen path violates host confinement.
    pub fn handle_donor_browse_request(
        &mut self,
        window_id: DesktopWindowId,
        target: curvebook_ui_egui::egui_shell::DonorPickerTarget,
    ) -> Result<(), DesktopHostError> {
        let Some(path) = self.pick_donor_file_path(window_id)? else {
            return Ok(());
        };
        self.record_picked_dialog_path(
            super::DialogDirRole::Project,
            super::NativeFileDialogKind::OpenFile,
            "ui.donor.browse",
            std::path::Path::new(&path),
        );
        let win = self.window_mut(window_id)?;
        let mut batch = curvebook_ui_egui::egui_shell::PendingUiIntents::default();
        batch.push(curvebook_ui_egui::egui_shell::UiIntent::LoadDonorProjectFile { target, path });
        let _ = win.commit_ui_intent_batch(&mut batch);
        Ok(())
    }

    /// Copy from the active inline editor, selected table cells, or active graph/layout into both
    /// the OS pasteboard and the host's fallback clipboard state.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if `window_id` is unknown or clipboard serialization fails.
    pub fn cut_selection(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        {
            let win = self.window(window_id)?;
            if !win.app.inline_editor.active {
                if win.stage_is_blocked_by_modal_or_overlay() {
                    return Ok(DesktopEventOutcome {
                        handled: false,
                        action: String::from("clipboard.cut_blocked_by_overlay"),
                        window_id: Some(window_id),
                        command_id: Some(String::from("edit.cut")),
                        ..Default::default()
                    });
                }
                let active_ds = win.focused_visible_sheet_id().as_ref().and_then(|id| win.app.document().data_sheet(id));
                let has_cuttable_selection = active_ds.is_some_and(|ds| {
                    !ds.frozen && !matches!(win.app.grid.clipboard_target(ds), curvebook_ui_egui::grid_view::GridClipboardTarget::WholeSheetFallback)
                });
                if !has_cuttable_selection {
                    return Ok(DesktopEventOutcome {
                        handled: false,
                        action: String::from("clipboard.cut_nothing_selected"),
                        window_id: Some(window_id),
                        command_id: Some(String::from("edit.cut")),
                        ..Default::default()
                    });
                }
            }
        }
        let copy_out = self.handle_clipboard_copy(window_id)?;
        let isolated = self.is_os_clipboard_isolated(window_id);
        let os_clipboard_ok = isolated
            || copy_out.command_result.as_ref().and_then(|v| v.get("os_clipboard")).and_then(|s| s.get("available")).and_then(Value::as_bool)
                == Some(true);
        if !copy_out.handled || !os_clipboard_ok {
            return Ok(DesktopEventOutcome {
                handled: false,
                action: copy_out.action.replacen("copied", "cut", 1),
                command_id: Some(String::from("edit.cut")),
                ..copy_out
            });
        }
        let win = self.window_mut(window_id)?;
        if win.app.inline_editor.active {
            win.app.inline_editor.buffer.clear();
            win.app.inline_editor.caret_byte = 0;
            if matches!(win.app.inline_editor.target, Some(InlineEditorTarget::GridCell { .. } | InlineEditorTarget::GridXCell { .. })) {
                win.app.grid.tool.editing_buffer = Some(win.app.inline_editor.buffer.clone());
            }
        } else if let Some(sheet_id) = win.focused_visible_sheet_id()
            && let Some(ds) = win.app.document().data_sheet(&sheet_id).cloned()
            && !ds.frozen
        {
            let target = win.app.grid.clipboard_target(&ds);
            let x_readonly = matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }));
            let multi_x_clear = (!x_readonly
                && win.app.grid.active_cell_for_sheet(&sheet_id).is_none()
                && matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)))
            .then(|| win.app.grid.active_x_range_for_sheet(&sheet_id))
            .flatten()
            .filter(|((ar, asub), (br, bsub))| ar != br || asub != bsub)
            .and_then(|((ar, asub), (br, bsub))| {
                let max_row = ds.archetype.row_count().checked_sub(1)?;
                let r0 = ar.min(br);
                let r1 = ar.max(br).min(max_row);
                (r0 <= max_row).then(|| {
                    json!({
                        "sheet_id": ds.id.as_str(),
                        "clear_range": {
                            "row_start": r0,
                            "row_end": r1,
                            "subcol_start": asub.min(bsub),
                            "subcol_end": asub.max(bsub),
                        },
                    })
                })
            });
            if let Some(x_range_params) = multi_x_clear {
                let _ = win.execute_and_journal("table.setXCells", x_range_params)?;
            } else if !x_readonly && let Some(x_params) = target.clear_x_cell_request(&ds) {
                let _ = win.execute_and_journal("table.setXCells", x_params)?;
            } else {
                let clear_reqs = target.clear_cells_requests(&ds);
                if clear_reqs.len() == 1 {
                    if let Some(params) = clear_reqs.into_iter().next() {
                        let _ = win.execute_and_journal("table.clearCells", params)?;
                    }
                } else if !clear_reqs.is_empty() {
                    win.with_rollback_checkpoint(
                        |app| {
                            app.session_mut()
                                .execute_atomic_group(|sess| {
                                    for params in clear_reqs {
                                        let _ = sess.execute("table.clearCells", params)?;
                                    }
                                    Ok::<_, curvebook_engine::EngineError>(())
                                })
                                .map_err(DesktopHostError::from)?;
                            app.sync_views();
                            Ok(((), Some(String::from("table.clearCells"))))
                        },
                        |err| err,
                    )?;
                }
            }
        }
        Ok(DesktopEventOutcome { action: copy_out.action.replacen("copied", "cut", 1), command_id: Some(String::from("edit.cut")), ..copy_out })
    }

    fn format_os_clipboard_write(
        base_action: &str,
        write_res: Result<OsAdapterStatus, UiOsError>,
    ) -> Result<(bool, String, Value), DesktopHostError> {
        match write_res {
            Ok(status) => {
                let action = if status.available { base_action.to_owned() } else { format!("{base_action}_os_unavailable") };
                let payload = serde_json::to_value(&status)
                    .map_err(|err| DesktopHostError::InvalidInput(format!("failed to serialize clipboard status: {err}")))?;
                Ok((true, action, json!({ "os_clipboard": payload })))
            }
            Err(err) => Ok((
                false,
                format!("{base_action}_os_failed"),
                json!({ "os_clipboard": { "available": false, "synced": false, "error": err.to_string() } }),
            )),
        }
    }

    fn read_paste_text_from_os_or_cache(
        &mut self,
        window_id: DesktopWindowId,
        inline_active: bool,
    ) -> Result<Result<(String, Option<Value>), DesktopEventOutcome>, DesktopHostError> {
        let isolated = self.is_os_clipboard_isolated(window_id);
        let os_read = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.read_text() };
        match os_read {
            Ok(status) if status.available => {
                let Some(os_text) = status.text.clone().filter(|t| !t.is_empty()) else {
                    let action = if !inline_active && self.clipboard_bundle.is_some() {
                        String::from("clipboard.paste_bundle_not_tabular")
                    } else {
                        String::from("clipboard.paste_empty")
                    };
                    return Ok(Err(DesktopEventOutcome {
                        command_result: Some(json!({ "os_clipboard": status })),
                        ..DesktopEventOutcome::window_action(false, window_id, action)
                    }));
                };
                let is_own_bundle_markup = !inline_active
                    && self
                        .clipboard_bundle
                        .as_ref()
                        .is_some_and(|b| (!b.svg.is_empty() && os_text == b.svg) || (!b.html.is_empty() && os_text == b.html));
                if is_own_bundle_markup {
                    return Ok(Err(DesktopEventOutcome::window_action(false, window_id, "clipboard.paste_bundle_not_tabular")));
                }
                Ok(Ok((os_text, None)))
            }
            Ok(status) => {
                let status_val = serde_json::to_value(&status).ok();
                let payload = status_val.clone().unwrap_or_else(|| json!(status));
                // Only fall back to the internal mirror when no system clipboard backend is
                // available (headless or isolated mode), attaching the unavailability note for
                // live sessions (`CB-1967`).
                if let Some(cached) = self.clipboard_text.clone() {
                    let note = if isolated { None } else { status_val };
                    return Ok(Ok((cached, note)));
                }
                let action = if self.clipboard_bundle.is_some() { "clipboard.paste_bundle_not_tabular" } else { "clipboard.paste_os_unavailable" };
                Ok(Err(DesktopEventOutcome {
                    command_result: Some(json!({ "os_clipboard": payload })),
                    ..DesktopEventOutcome::window_action(false, window_id, action)
                }))
            }
            Err(err) => {
                // When an active system clipboard failed to return text (e.g. non-text contents or
                // tool error), never silently substitute an older CurveBook copy (`CB-1967`).
                let err_val = json!({ "available": false, "synced": false, "error": err.to_string() });
                Ok(Err(DesktopEventOutcome {
                    command_result: Some(json!({ "os_clipboard": err_val })),
                    ..DesktopEventOutcome::window_action(false, window_id, "clipboard.paste_os_failed")
                }))
            }
        }
    }

    pub(super) fn handle_clipboard_copy(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        enum CopyTarget {
            InlineText(String),
            TableTsv(String),
            Bundle { sheet_id: SheetId, bundle: Box<ClipboardBundle> },
            NothingSelected,
        }

        let flavors = self.clipboard_adapter.preferred_flavors();
        let target = {
            let win = self.window_mut(window_id)?;
            if !win.app.inline_editor.active && win.stage_is_blocked_by_modal_or_overlay() {
                return Ok(DesktopEventOutcome {
                    handled: false,
                    action: String::from("clipboard.copy_blocked_by_overlay"),
                    window_id: Some(window_id),
                    command_id: Some(String::from("edit.copy")),
                    ..Default::default()
                });
            }
            if win.app.inline_editor.active {
                CopyTarget::InlineText(win.app.inline_editor.buffer.clone())
            } else {
                let focused_sheet_id = win.focused_visible_sheet_id();
                if let Some(ds) = focused_sheet_id.as_ref().and_then(|id| win.app.document().data_sheet(id)) {
                    let dec = win.app.number_preset().decimal_separator;
                    let sel = win.app.grid.prepare_clipboard_selection(ds, dec).map_err(curvebook_ui_egui::UiError::Clipboard)?;
                    CopyTarget::TableTsv(sel.tsv)
                } else if let Some(rs_id) = focused_sheet_id.as_ref().filter(|id| win.app.document().result_sheet(id).is_some()) {
                    let outcome = curvebook_ui_egui::dialogs_canvas::copy_result_table_to_clipboard(&mut win.app, rs_id.as_str(), false);
                    outcome
                        .handled
                        .then_some(outcome.command_result)
                        .flatten()
                        .and_then(|val| val.get("copied_text").and_then(Value::as_str).map(ToOwned::to_owned))
                        .filter(|s| !s.is_empty())
                        .map_or(CopyTarget::NothingSelected, CopyTarget::TableTsv)
                } else if let Some(sheet_id) =
                    focused_sheet_id.filter(|id| matches!(win.app.document().sheet_section(id), Some(SheetSection::Graphs | SheetSection::Layouts)))
                {
                    CopyTarget::Bundle {
                        sheet_id: sheet_id.clone(),
                        bundle: Box::new(
                            ClipboardBundle::from_sheet_with_flavors(win.app.session(), &sheet_id, FIGURE_CLIPBOARD_DPI, flavors)
                                .map_err(DesktopHostError::InvalidInput)?,
                        ),
                    }
                } else {
                    CopyTarget::NothingSelected
                }
            }
        };

        let isolated = self.is_os_clipboard_isolated(window_id);
        let mut bundle_meta: Option<serde_json::Map<String, Value>> = None;
        let (copied_text, copied_bundle, base_action, write_res) = match target {
            CopyTarget::InlineText(text) => {
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(&text) };
                (Some(text), None, "clipboard.copied_inline_text", res)
            }
            CopyTarget::TableTsv(tsv) => {
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(&tsv) };
                (Some(tsv), None, "clipboard.copied_tsv", res)
            }
            CopyTarget::Bundle { sheet_id, bundle } => {
                bundle_meta = Some(clipboard_bundle_meta_json(&sheet_id, &bundle));
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_bundle(&bundle) };
                (None, Some(*bundle), "clipboard.copied_bundle", res)
            }
            CopyTarget::NothingSelected => {
                return Ok(DesktopEventOutcome::window_action(false, window_id, "clipboard.copy_nothing_selected"));
            }
        };

        self.clipboard_text = copied_text;
        self.clipboard_bundle = copied_bundle;
        let (write_ok, action, mut result_json) = Self::format_os_clipboard_write(base_action, write_res)?;
        if let (Some(obj), Some(meta)) = (result_json.as_object_mut(), bundle_meta) {
            for (k, v) in meta {
                obj.insert(k, v);
            }
        }
        Ok(DesktopEventOutcome { handled: write_ok, ..DesktopEventOutcome::command(window_id, action, "edit.copy", Some(result_json)) })
    }

    /// Deprecated compatibility alias for ordinary figure Copy (`ui.clipboard.copyForSlides`, `PR121-01`).
    ///
    /// # Errors
    /// Returns an error if the window does not exist or vector/raster clipboard generation fails.
    pub fn handle_clipboard_copy_for_slides(&mut self, window_id: DesktopWindowId, dpi: u16) -> Result<DesktopEventOutcome, DesktopHostError> {
        let sheet_id = {
            let win = self.window(window_id)?;
            if win.stage_is_blocked_by_modal_or_overlay() {
                return Ok(DesktopEventOutcome {
                    handled: false,
                    action: String::from("clipboard.copy_blocked_by_overlay"),
                    window_id: Some(window_id),
                    command_id: Some(String::from("ui.clipboard.copyForSlides")),
                    ..Default::default()
                });
            }
            let doc = win.app.document();
            win.focused_visible_sheet_id()
                .filter(|id| matches!(doc.sheet_section(id), Some(SheetSection::Graphs | SheetSection::Layouts)))
                .or_else(|| resolve_renderable_sheet_id(doc))
        };
        let Some(sheet_id) = sheet_id else {
            return Ok(DesktopEventOutcome::window_action(false, window_id, "clipboard.copy_nothing_selected"));
        };
        let flavors = self.clipboard_adapter.preferred_flavors();
        let bundle = ClipboardBundle::from_sheet_with_flavors(self.window(window_id)?.app.session(), &sheet_id, dpi, flavors)
            .map_err(DesktopHostError::InvalidInput)?;
        let write_res =
            if self.is_os_clipboard_isolated(window_id) { isolated_clipboard_status() } else { self.clipboard_adapter.write_bundle(&bundle) };
        let mut meta = clipboard_bundle_meta_json(&sheet_id, &bundle);
        meta.insert(String::from("deprecated_alias_for"), json!("edit.copy"));
        self.clipboard_text = None;
        self.clipboard_bundle = Some(bundle);
        let (write_ok, action, mut result_json) = Self::format_os_clipboard_write("clipboard.copied_bundle", write_res)?;
        if let Some(obj) = result_json.as_object_mut() {
            for (k, v) in meta {
                obj.insert(k, v);
            }
        }
        Ok(DesktopEventOutcome {
            handled: write_ok,
            ..DesktopEventOutcome::command(window_id, action, "ui.clipboard.copyForSlides", Some(result_json))
        })
    }

    /// Copy plain text (for example an error or warning banner message) into both the internal
    /// clipboard mirror and the configured OS clipboard adapter.
    ///
    /// # Errors
    /// Returns an error if `window_id` is unknown or the clipboard adapter fails unexpectedly.
    pub fn copy_plain_text(&mut self, window_id: DesktopWindowId, text: &str) -> Result<DesktopEventOutcome, DesktopHostError> {
        let _ = self.window(window_id)?;
        let write_res = if self.is_os_clipboard_isolated(window_id) { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(text) };
        self.clipboard_text = Some(text.to_owned());
        self.clipboard_bundle = None;
        let (write_ok, action, result_json) = Self::format_os_clipboard_write("clipboard.copied_notice_text", write_res)?;
        Ok(DesktopEventOutcome { command_result: Some(result_json), ..DesktopEventOutcome::window_action(write_ok, window_id, action) })
    }

    fn attach_os_clipboard_note(command_result: &mut Option<Value>, note: Value) {
        match command_result {
            Some(Value::Object(map)) => {
                map.insert(String::from("os_clipboard"), note);
            }
            _ => {
                *command_result = Some(json!({ "os_clipboard": note }));
            }
        }
    }

    /// Edit › Paste: place an image or copied result table on an active graph or layout (the same
    /// path as Cmd/Ctrl+V there), and paste tabular text into a data table otherwise.
    pub(super) fn handle_menu_paste(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win = self.window_mut(window_id)?;
        if !win.app.inline_editor.active && win.stage_is_blocked_by_modal_or_overlay() {
            return Ok(DesktopEventOutcome {
                handled: false,
                action: String::from("clipboard.paste_blocked_by_overlay"),
                window_id: Some(window_id),
                command_id: Some(String::from("edit.paste")),
                ..Default::default()
            });
        }
        let focused_sheet_id = win.focused_visible_sheet_id();
        let figure_target = (!win.app.inline_editor.active)
            .then_some(focused_sheet_id)
            .flatten()
            .filter(|id| win.app.document().graph_sheet(id).is_some() || win.app.document().layout_sheet(id).is_some());
        let Some(target_sheet_id) = figure_target else {
            return self.handle_clipboard_paste(window_id, None);
        };
        let seq_before = win.app.mutation_seq();
        let mut intents = PendingUiIntents::default();
        intents.push(UiIntent::CanvasPaste { target_sheet_id, anchor_pt: None });
        win.commit_ui_intent_batch(&mut intents)?
            .into_first_error_result()
            .map_err(|err| DesktopHostError::InvalidInput(err.message().to_owned()))?;
        let pasted = win.app.mutation_seq() != seq_before;
        let action = if pasted { "clipboard.pasted_figure_object" } else { "clipboard.paste_nothing_for_figure" };
        Ok(DesktopEventOutcome { handled: pasted, ..DesktopEventOutcome::command(window_id, action, "edit.paste", None) })
    }

    pub(super) fn handle_clipboard_paste(
        &mut self,
        window_id: DesktopWindowId,
        text_override: Option<String>,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        self.handle_clipboard_paste_at(window_id, None, text_override, false)
    }

    pub(super) fn handle_clipboard_paste_with_transpose(
        &mut self,
        window_id: DesktopWindowId,
        text_override: Option<String>,
        transpose: bool,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        self.handle_clipboard_paste_at(window_id, None, text_override, transpose)
    }

    /// Paste tabular or inline text into `window_id`, honoring an explicit `start_coord` target
    /// (for example from a grid context menu) or the active sheet's selection (`CB-1877`, `CB-1963`).
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if `window_id` is unknown or executing the paste command fails.
    pub fn handle_clipboard_paste_at(
        &mut self,
        window_id: DesktopWindowId,
        start_coord: Option<GridCellCoord>,
        text_override: Option<String>,
        transpose: bool,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let inline_active = !transpose && start_coord.is_none() && self.window(window_id)?.app.inline_editor.active;
        if !inline_active && self.window(window_id)?.stage_is_blocked_by_modal_or_overlay() {
            return Ok(DesktopEventOutcome::window_action(false, window_id, "clipboard.paste_blocked_by_overlay"));
        }
        let (paste_text, os_note) = match text_override {
            Some(explicit) => (explicit, None),
            None => match self.read_paste_text_from_os_or_cache(window_id, inline_active)? {
                Ok(pair) => pair,
                Err(outcome) => return Ok(outcome),
            },
        };

        if inline_active {
            let win = self.window_mut(window_id)?;
            win.app.inline_editor.insert_text(&paste_text);
            if matches!(win.app.inline_editor.target, Some(InlineEditorTarget::GridCell { .. } | InlineEditorTarget::GridXCell { .. })) {
                win.app.grid.tool.editing_buffer = Some(win.app.inline_editor.buffer.clone());
            }
            let mut command_result = Some(json!({ "text": win.app.inline_editor.buffer }));
            if let Some(note) = os_note {
                Self::attach_os_clipboard_note(&mut command_result, note);
            }
            return Ok(DesktopEventOutcome {
                handled: true,
                action: String::from("inline_edit.text_input"),
                window_id: Some(window_id),
                command_result,
                ..Default::default()
            });
        }

        let win = self.window_mut(window_id)?;
        // Refuse tabular paste unless the focused visible sheet is a DataSheet; never silently
        // target a hidden first data sheet or unfocused split pane (`CB-1963`).
        let target_sheet_id = win.focused_visible_sheet_id().filter(|id| win.app.document().data_sheet(id).is_some());

        let Some(sheet_id) = target_sheet_id else {
            return Ok(DesktopEventOutcome {
                handled: false,
                action: String::from("clipboard.paste_no_datasheet"),
                window_id: Some(window_id),
                ..Default::default()
            });
        };

        let clean_paste = paste_text.trim_prefix('\u{FEFF}').replace('\0', "");
        let x_anchor = win
            .app
            .grid
            .active_x_range_for_sheet(&sheet_id)
            .map(|((ar, asub), (br, bsub))| (ar.min(br), asub.min(bsub)))
            .or_else(|| win.app.grid.active_x_cell_for_sheet(&sheet_id));
        if start_coord.is_none()
            && win.app.grid.active_cell_for_sheet(&sheet_id).is_none()
            && let Some((xr, xs)) = x_anchor
        {
            if transpose {
                return Err(DesktopHostError::InvalidInput(String::from("Paste Transpose is not supported on X/Time columns.")));
            }
            return Self::paste_text_into_active_x_cell(win, window_id, &sheet_id, xr, xs, &clean_paste, os_note);
        }

        if start_coord.is_none()
            && (win.app.grid.has_discontiguous_selection_for_sheet(&sheet_id) || win.app.grid.selected_ranges_for_sheet(&sheet_id).len() > 1)
        {
            return Err(DesktopHostError::InvalidInput(String::from(
                "Cannot paste into a discontiguous selection; select a single cell or contiguous range first.",
            )));
        }

        let Some(anchor_coord) = start_coord.or_else(|| win.app.grid.paste_anchor_for_sheet(&sheet_id)) else {
            win.app.canvas_dialogs.publish_notice(
                curvebook_ui_egui::NoticeSeverity::Warning,
                String::from("Select a cell before pasting."),
                None,
                Some(curvebook_ui_egui::NoticeKey::Operation(String::from("clipboard"))),
            );
            return Ok(DesktopEventOutcome::window_action(false, window_id, "clipboard.paste_no_selection"));
        };
        let anchor = json!({ "row": anchor_coord.row, "col": anchor_coord.col, "subcol": anchor_coord.subcol });
        let dec_char = win.app.number_preset().decimal_separator;
        let inferred_delim = if dec_char == ',' && !clean_paste.contains('\t') && clean_paste.contains(';') {
            ';'
        } else if clean_paste.contains('\t') || (dec_char == ',' && clean_paste.lines().all(|line| line.matches(',').count() <= 1)) {
            '\t'
        } else if dec_char != ',' && clean_paste.contains(',') {
            ','
        } else {
            '\t'
        };
        let propagate_title_header =
            transpose && curvebook_ui_egui::grid_view::should_propagate_transposed_headers(&clean_paste, anchor_coord, inferred_delim, dec_char);
        let mut params = json!({
            "sheet_id": sheet_id.as_str(),
            "text": clean_paste,
            "decimal_separator": if dec_char == ',' { "," } else { "auto" },
            "anchor": anchor,
            "propagate_title_header": propagate_title_header,
        });
        if dec_char == ','
            && !clean_paste.contains(';')
            && (clean_paste.contains('\t') || clean_paste.lines().all(|line| line.matches(',').count() <= 1))
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert(String::from("delimiter"), json!("\t"));
        }
        let cmd_id = if transpose { "table.pasteTranspose" } else { "table.paste" };
        let outcome = win.execute_and_journal(cmd_id, params)?;
        let mut command_result = Some(outcome.payload);
        if let Some(note) = os_note {
            Self::attach_os_clipboard_note(&mut command_result, note);
        }
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from(if transpose { "clipboard.pasted_table_transpose" } else { "clipboard.pasted_table" }),
            window_id: Some(window_id),
            command_id: Some(String::from(cmd_id)),
            command_result,
            ..Default::default()
        })
    }

    fn paste_text_into_active_x_cell(
        win: &mut DesktopWindowSession,
        window_id: DesktopWindowId,
        sheet_id: &SheetId,
        x_row: usize,
        x_subcol: usize,
        text: &str,
        os_note: Option<Value>,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let number_preset = win.app.number_preset();
        let plan = {
            let Some(ds) = win.app.document().data_sheet(sheet_id) else {
                return Err(DesktopHostError::InvalidInput(format!("data sheet `{}` not found", sheet_id.as_str())));
            };
            if ds.frozen {
                return Err(DesktopHostError::InvalidInput(String::from("Data sheet is frozen (read-only).")));
            }
            match &ds.archetype {
                TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) => {
                    return Err(DesktopHostError::InvalidInput(String::from("X column is a generated sequence (read-only).")));
                }
                TableArchetype::Xy(_) | TableArchetype::Survival(_) => {}
                _ => return Err(DesktopHostError::InvalidInput(String::from("active sheet does not have an X/Time column"))),
            }
            (text.contains('\n') || text.contains('\t')).then(|| plan_x_column_paste(ds, x_row, x_subcol, text, &number_preset)).transpose()?
        };

        let dec = if number_preset.decimal_separator == ',' { "," } else { "." };
        let payload = if let Some(plan) = plan {
            win.with_rollback_checkpoint(
                |app| {
                    let payload = app
                        .session_mut()
                        .execute_atomic_group(|sess| {
                            let mut payload = Value::Null;
                            for (command_id, params) in plan.commands {
                                payload = sess.execute(command_id, params)?.payload;
                            }
                            Ok::<_, curvebook_engine::EngineError>(payload)
                        })
                        .map_err(DesktopHostError::from)?;
                    app.grid.select_x_cell_for_sheet(sheet_id, x_row, x_subcol);
                    app.sync_views();
                    Ok((payload, Some(String::from("table.setXCells"))))
                },
                |err| err,
            )?
        } else {
            let scalar = parse_grid_scalar_value(text, &number_preset);
            let outcome = win.execute_and_journal(
                "table.setXCells",
                json!({
                    "sheet_id": sheet_id.as_str(),
                    "row": x_row,
                    "subcol": x_subcol,
                    "value": scalar,
                    "decimal_separator": dec,
                }),
            )?;
            win.app.grid.select_x_cell_for_sheet(sheet_id, x_row, x_subcol);
            win.app.sync_views();
            outcome.payload
        };

        let mut command_result = Some(payload);
        if let Some(note) = os_note {
            Self::attach_os_clipboard_note(&mut command_result, note);
        }
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("clipboard.pasted_x_column"),
            window_id: Some(window_id),
            command_id: Some(String::from("table.setXCells")),
            command_result,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_host::DesktopHostConfig;
    use curvebook_ui_egui::{StubPlatformClipboardAdapter, ViewportMetrics};
    use std::sync::Arc;

    #[test]
    fn cut_selection_syncs_grid_tool_editing_buffer() -> Result<(), Box<dyn std::error::Error>> {
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            clipboard_adapter: Some(Arc::new(StubPlatformClipboardAdapter::new())),
            initial_viewport: vp,
            ..DesktopHostConfig::default()
        });
        let win_id = rt.open_window(None, vp)?;
        {
            let win = rt.window_mut(win_id)?;
            win.app.inline_editor.active = true;
            win.app.inline_editor.buffer = String::from("42.5");
            win.app.inline_editor.caret_byte = 4;
            win.app.inline_editor.target =
                Some(InlineEditorTarget::GridCell { sheet_id: SheetId::from("ds-1"), coord: curvebook_ui_egui::GridCellCoord::new(0, 0, 0) });
            win.app.grid.tool.editing_buffer = Some(String::from("42.5"));
        }
        let outcome = rt.cut_selection(win_id)?;
        assert!(outcome.handled);
        let win = rt.window(win_id)?;
        assert!(win.app.inline_editor.buffer.is_empty());
        assert_eq!(win.app.grid.tool.editing_buffer.as_deref(), Some(""), "cut_selection must clear grid.tool.editing_buffer");
        Ok(())
    }

    #[derive(Debug)]
    struct FailingClipboardAdapter;

    impl curvebook_ui_egui::PlatformClipboardAdapter for FailingClipboardAdapter {
        fn write_text(&self, _text: &str) -> Result<OsAdapterStatus, UiOsError> {
            Err(UiOsError::Clipboard(String::from("simulated clipboard write failure")))
        }

        fn write_bundle(&self, _bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiOsError> {
            Err(UiOsError::Clipboard(String::from("simulated bundle failure")))
        }

        fn read_text(&self) -> Result<OsAdapterStatus, UiOsError> {
            Err(UiOsError::Clipboard(String::from("clipboard contains non-text image")))
        }
    }

    #[test]
    fn paste_refuses_non_datasheet_active_sheet_and_ignores_stale_other_sheet_selection() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};
        use curvebook_engine::Session;

        let mut col_a = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 10)?;
        col_a.data_sets[0].cells[0][0] = Cell::number(0.5);
        let col_b = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 10)?;
        let mut doc = ProjectDocument::new("Paste Isolation")?;
        doc.add_data_sheet(DataSheet::new("ds-a", "Sheet A", TableArchetype::Column(col_a))?)?;
        doc.add_data_sheet(DataSheet::new("ds-b", "Sheet B", TableArchetype::Column(col_b))?)?;
        doc.active_sheet_id = Some(SheetId::from("ds-a"));

        let mut session = Session::from_document(doc);
        session.execute(
            "analysis.run",
            json!({
                "source_sheet_id": "ds-a",
                "sheet_id": "res-1",
                "kind": {
                    "DescriptiveStats": {
                        "aggregation": "PerSubcolumn",
                        "custom_upper_percentile": null,
                        "run_normality_battery": false,
                        "hypothetical_value": null
                    }
                }
            }),
        )?;

        let stub = Arc::new(StubPlatformClipboardAdapter::new());
        stub.seed_text("999");
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt =
            DesktopHostRuntime::new(DesktopHostConfig { clipboard_adapter: Some(stub), initial_viewport: vp, ..DesktopHostConfig::default() });
        let wid = rt.open_window_with_session(session, vp, false)?;

        // CB-1963: with Results sheet active, pasting must be refused and must not overwrite ds-a (0,0,0).
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "res-1" }))?;
        let res_paste = rt.handle_clipboard_paste(wid, None)?;
        assert!(!res_paste.handled, "paste on Results sheet must be refused");
        assert_eq!(res_paste.action, "clipboard.paste_no_datasheet");
        let ds_a = rt.window(wid)?.app.document().data_sheet(&SheetId::from("ds-a")).ok_or("missing ds-a")?;
        assert_eq!(ds_a.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(0.5));

        // CB-1877 / F14a: select (8, 3, 0) on ds-a, switch to ds-b without selecting on ds-b;
        // paste must be refused without mutating either (0, 0, 0) or (8, 3, 0), and once (0, 0, 0)
        // is selected on ds-b, paste writes strictly to (0, 0, 0) while leaving (8, 3, 0) empty.
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "ds-a" }))?;
        rt.window_mut(wid)?.app.grid.select_single_for_sheet(&SheetId::from("ds-a"), GridCellCoord::new(8, 3, 0));
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "ds-b" }))?;
        let b_paste_unselected = rt.handle_clipboard_paste(wid, None)?;
        assert!(!b_paste_unselected.handled, "paste on unselected ds-b must be refused");
        assert_eq!(b_paste_unselected.action, "clipboard.paste_no_selection");
        assert_eq!(rt.window(wid)?.app.canvas_dialogs.status_banner.as_deref(), Some("Select a cell before pasting."));
        let ds_b_unselected = rt.window(wid)?.app.document().data_sheet(&SheetId::from("ds-b")).ok_or("missing ds-b")?;
        assert!(ds_b_unselected.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty));
        assert!(ds_b_unselected.cell(CellCoord::new(8, 3, 0)).is_some_and(Cell::is_empty));

        rt.window_mut(wid)?.app.grid.select_single_for_sheet(&SheetId::from("ds-b"), GridCellCoord::new(0, 0, 0));
        let b_paste = rt.handle_clipboard_paste(wid, None)?;
        assert!(b_paste.handled);
        let ds_b = rt.window(wid)?.app.document().data_sheet(&SheetId::from("ds-b")).ok_or("missing ds-b")?;
        assert_eq!(ds_b.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(999.0));
        assert!(ds_b.cell(CellCoord::new(8, 3, 0)).is_some_and(Cell::is_empty));
        Ok(())
    }

    #[test]
    fn paste_targets_active_x_cell_on_xy_sheet() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{Cell, CellCoord, DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
        use curvebook_engine::Session;

        let xy = XyTable::new(SubcolumnMode::Single, 1, 4)?;
        let mut doc = ProjectDocument::new("XY Paste")?;
        doc.add_data_sheet(DataSheet::new("xy-1", "Curve", TableArchetype::Xy(xy))?)?;
        doc.active_sheet_id = Some(SheetId::from("xy-1"));

        let stub = Arc::new(StubPlatformClipboardAdapter::new());
        stub.seed_text("12.5\t44.0\n25.0\t88.0");
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt =
            DesktopHostRuntime::new(DesktopHostConfig { clipboard_adapter: Some(stub), initial_viewport: vp, ..DesktopHostConfig::default() });
        let wid = rt.open_window_with_session(Session::from_document(doc), vp, false)?;
        rt.window_mut(wid)?.app.grid.select_x_cell_for_sheet(&SheetId::from("xy-1"), 1, 0);

        let out = rt.handle_clipboard_paste(wid, None)?;
        assert!(out.handled);
        assert_eq!(out.action, "clipboard.pasted_x_column");
        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::from("xy-1")).ok_or("missing xy-1")?;
        assert_eq!(ds.x_or_time_cell(1, 0).and_then(|c| c.active_number()), Some(12.5));
        assert_eq!(ds.x_or_time_cell(2, 0).and_then(|c| c.active_number()), Some(25.0));
        assert_eq!(ds.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()), Some(44.0));
        assert_eq!(ds.cell(CellCoord::new(2, 0, 0)).and_then(|c| c.active_number()), Some(88.0));
        assert!(ds.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty));
        Ok(())
    }

    fn paste_into_empty_x_column(
        text: &str,
        rows: usize,
        preset: curvebook_ui_egui::LocalePreset,
    ) -> Result<Vec<Option<f64>>, Box<dyn std::error::Error>> {
        use curvebook_doc::{Cell, DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
        use curvebook_engine::Session;

        let mut doc = ProjectDocument::new("XY Paste")?;
        doc.add_data_sheet(DataSheet::new("xy-1", "Curve", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, rows)?))?)?;
        let sid = SheetId::from("xy-1");
        doc.active_sheet_id = Some(sid.clone());
        let stub = Arc::new(StubPlatformClipboardAdapter::new());
        stub.seed_text(text);
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt =
            DesktopHostRuntime::new(DesktopHostConfig { clipboard_adapter: Some(stub), initial_viewport: vp, ..DesktopHostConfig::default() });
        let wid = rt.open_window_with_session(Session::from_document(doc), vp, false)?;
        {
            let app = &mut rt.window_mut(wid)?.app;
            let _ = app.set_locale(&preset.locale);
            let pref = match preset.decimal_separator {
                ',' => curvebook_ui_egui::NumberFormatPreference::CommaDecimal,
                '.' => curvebook_ui_egui::NumberFormatPreference::DotDecimal,
                _ => curvebook_ui_egui::NumberFormatPreference::FollowUiLanguage,
            };
            let _ = app.set_number_format(pref);
        }
        rt.window_mut(wid)?.app.grid.select_x_cell_for_sheet(&sid, 0, 0);
        assert!(rt.handle_clipboard_paste(wid, None)?.handled);
        let ds = rt.window(wid)?.app.document().data_sheet(&sid).ok_or("missing xy-1")?;
        Ok((0..ds.archetype.row_count()).map(|r| ds.x_or_time_cell(r, 0).and_then(Cell::active_number)).collect())
    }

    #[test]
    fn x_only_paste_longer_than_the_table_adds_rows() -> Result<(), Box<dyn std::error::Error>> {
        let xs = paste_into_empty_x_column("1\n2\n3\n4\n5\n", 4, curvebook_ui_egui::LocalePreset::for_locale("en"))?;
        assert_eq!(xs, (1..=5).map(|v| Some(f64::from(v))).collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn x_paste_reads_grouped_numbers_in_comma_locales() -> Result<(), Box<dyn std::error::Error>> {
        let de = curvebook_ui_egui::LocalePreset::for_locale("de");
        assert_eq!(paste_into_empty_x_column("1.234\n2,5", 2, de.clone())?, vec![Some(1234.0), Some(2.5)]);
        assert_eq!(paste_into_empty_x_column("1.234", 1, de)?, vec![Some(1234.0)]);
        Ok(())
    }

    #[test]
    fn cut_preserves_cells_on_clipboard_failure_or_unavailability_and_undoes_multiblock_atomically() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};
        use curvebook_engine::Session;

        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 6)?;
        for r in 0..6 {
            for (c, ds) in col.data_sets.iter_mut().enumerate() {
                ds.cells[r][0] = Cell::number(((r + 1) * 10 + (c + 1)) as f64);
            }
        }
        let mut doc = ProjectDocument::new("Cut Atomicity")?;
        doc.add_data_sheet(DataSheet::new("ds-1", "Table", TableArchetype::Column(col))?)?;
        doc.active_sheet_id = Some(SheetId::from("ds-1"));

        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            clipboard_adapter: Some(Arc::new(FailingClipboardAdapter)),
            initial_viewport: vp,
            ..DesktopHostConfig::default()
        });
        let wid = rt.open_window_with_session(Session::from_document(doc), vp, false)?;
        {
            let win = rt.window_mut(wid)?;
            let ds = win.app.document().data_sheet(&SheetId::from("ds-1")).ok_or("missing")?.clone();
            win.app.grid.select_single_for_sheet(&ds.id, GridCellCoord::new(0, 0, 0));
            win.app.grid.toggle_cmd_selection(&ds, GridCellCoord::new(2, 1, 0));
            win.app.grid.toggle_cmd_selection(&ds, GridCellCoord::new(4, 2, 0));
        }

        // CB-1882: failing OS clipboard must NOT clear any cells.
        let fail_cut = rt.cut_selection(wid)?;
        assert!(!fail_cut.handled);
        assert_eq!(fail_cut.action, "clipboard.cut_tsv_os_failed");
        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::from("ds-1")).ok_or("missing")?;
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(11.0));
        assert_eq!(ds.cell(CellCoord::new(2, 1, 0)).and_then(|c| c.active_number()), Some(32.0));
        assert_eq!(ds.cell(CellCoord::new(4, 2, 0)).and_then(|c| c.active_number()), Some(53.0));

        // CB-1882: unavailable OS clipboard must also leave cells intact.
        rt.set_clipboard_adapter(Box::new(StubPlatformClipboardAdapter::unavailable()));
        let unavail_cut = rt.cut_selection(wid)?;
        assert!(!unavail_cut.handled);
        assert_eq!(unavail_cut.action, "clipboard.cut_tsv_os_unavailable");
        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::from("ds-1")).ok_or("missing")?;
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(11.0));

        // CB-1882: with working clipboard, cutting 3 disjoint blocks clears all 3 in ONE undo step.
        rt.set_clipboard_adapter(Box::new(StubPlatformClipboardAdapter::new()));
        let ok_cut = rt.cut_selection(wid)?;
        assert!(ok_cut.handled);
        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::from("ds-1")).ok_or("missing")?;
        assert!(ds.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty));
        assert!(ds.cell(CellCoord::new(2, 1, 0)).is_some_and(Cell::is_empty));
        assert!(ds.cell(CellCoord::new(4, 2, 0)).is_some_and(Cell::is_empty));

        rt.window_mut(wid)?.execute_and_journal("edit.undo", json!({}))?;
        let ds_restored = rt.window(wid)?.app.document().data_sheet(&SheetId::from("ds-1")).ok_or("missing")?;
        assert_eq!(ds_restored.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(11.0));
        assert_eq!(ds_restored.cell(CellCoord::new(2, 1, 0)).and_then(|c| c.active_number()), Some(32.0));
        assert_eq!(ds_restored.cell(CellCoord::new(4, 2, 0)).and_then(|c| c.active_number()), Some(53.0));
        Ok(())
    }

    #[test]
    fn paste_does_not_substitute_stale_cache_when_os_clipboard_read_errors() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};
        use curvebook_engine::Session;

        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2)?;
        col.data_sets[0].cells[0][0] = Cell::number(5.0);
        let mut doc = ProjectDocument::new("Paste Read Error")?;
        doc.add_data_sheet(DataSheet::new("ds-1", "Table", TableArchetype::Column(col))?)?;
        doc.active_sheet_id = Some(SheetId::from("ds-1"));

        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            clipboard_adapter: Some(Arc::new(StubPlatformClipboardAdapter::new())),
            initial_viewport: vp,
            ..DesktopHostConfig::default()
        });
        let wid = rt.open_window_with_session(Session::from_document(doc), vp, false)?;
        rt.window_mut(wid)?.app.grid.select_single_for_sheet(&SheetId::from("ds-1"), GridCellCoord::new(0, 0, 0));
        let copy_out = rt.handle_clipboard_copy(wid)?;
        assert!(copy_out.handled);
        assert_eq!(rt.clipboard_text.as_deref(), Some("5"));

        // Switch to adapter whose read_text() errors (e.g. non-text image on OS clipboard): CB-1967 must NOT paste "5" into (0, 1, 0).
        rt.set_clipboard_adapter(Box::new(FailingClipboardAdapter));
        rt.window_mut(wid)?.app.grid.select_single_for_sheet(&SheetId::from("ds-1"), GridCellCoord::new(0, 1, 0));
        let paste_out = rt.handle_clipboard_paste(wid, None)?;
        assert!(!paste_out.handled);
        assert_eq!(paste_out.action, "clipboard.paste_os_failed");
        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::from("ds-1")).ok_or("missing")?;
        assert!(ds.cell(CellCoord::new(0, 1, 0)).is_some_and(Cell::is_empty), "stale copy must not overwrite target cell on OS read error");
        Ok(())
    }

    #[test]
    fn x_range_paste_anchors_at_top_left_and_cut_clears_full_x_range() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{Cell, DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
        use curvebook_engine::Session;

        for (anchor, active) in [((0, 0), (2, 0)), ((2, 0), (0, 0))] {
            let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4)?;
            for r in 0..4 {
                xy.x_cells[r][0] = Cell::number((r + 1) as f64);
            }
            let mut doc = ProjectDocument::new("XY Range")?;
            doc.add_data_sheet(DataSheet::new("xy-1", "Curve", TableArchetype::Xy(xy))?)?;
            let sid = SheetId::from("xy-1");
            doc.active_sheet_id = Some(sid.clone());

            let stub = Arc::new(StubPlatformClipboardAdapter::new());
            stub.seed_text("91\n92");
            let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
            let mut rt =
                DesktopHostRuntime::new(DesktopHostConfig { clipboard_adapter: Some(stub), initial_viewport: vp, ..DesktopHostConfig::default() });
            let wid = rt.open_window_with_session(Session::from_document(doc), vp, false)?;
            rt.window_mut(wid)?.app.grid.select_x_range_for_sheet(&sid, anchor, active, vec![0, 1, 2]);
            let out = rt.handle_clipboard_paste(wid, None)?;
            assert!(out.handled);
            let ds = rt.window(wid)?.app.document().data_sheet(&sid).ok_or("missing")?;
            let got: Vec<Option<f64>> = (0..4).map(|r| ds.x_or_time_cell(r, 0).and_then(Cell::active_number)).collect();
            assert_eq!(got, vec![Some(91.0), Some(92.0), Some(3.0), Some(4.0)], "X range {anchor:?}->{active:?} paste must anchor at row 0");

            rt.window_mut(wid)?.app.grid.select_x_range_for_sheet(&sid, anchor, active, vec![0, 1, 2]);
            let cut = rt.cut_selection(wid)?;
            assert!(cut.handled);
            let ds2 = rt.window(wid)?.app.document().data_sheet(&sid).ok_or("missing")?;
            let after_cut: Vec<Option<f64>> = (0..4).map(|r| ds2.x_or_time_cell(r, 0).and_then(Cell::active_number)).collect();
            assert_eq!(after_cut, vec![None, None, None, Some(4.0)], "X range {anchor:?}->{active:?} cut must clear rows 0..=2");
        }
        Ok(())
    }

    #[test]
    fn discontiguous_paste_is_refused_and_unselected_cut_or_overlay_leaves_table_and_clipboard_intact() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};
        use curvebook_engine::Session;

        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
        for r in 0..4 {
            col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 10.0);
        }
        let mut doc = ProjectDocument::new("Guards")?;
        let sid = SheetId::from("ds-1");
        doc.add_data_sheet(DataSheet::new("ds-1", "Table", TableArchetype::Column(col))?)?;
        doc.active_sheet_id = Some(sid.clone());

        let stub = Arc::new(StubPlatformClipboardAdapter::new());
        stub.seed_text("SENTINEL");
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            clipboard_adapter: Some(Arc::clone(&stub) as Arc<dyn curvebook_ui_egui::PlatformClipboardAdapter>),
            initial_viewport: vp,
            ..DesktopHostConfig::default()
        });
        let wid = rt.open_window_with_session(Session::from_document(doc), vp, false)?;

        // F14b: Cut with no selection must not clobber the clipboard or clear cells.
        let cut_empty = rt.cut_selection(wid)?;
        assert!(!cut_empty.handled);
        assert_eq!(curvebook_ui_egui::PlatformClipboardAdapter::read_text(stub.as_ref())?.text.as_deref(), Some("SENTINEL"));

        // F12: Paste into discontiguous selection (0,0) + (2,0) must return Err and leave gap (1,0) untouched.
        {
            let win = rt.window_mut(wid)?;
            let ds = win.app.document().data_sheet(&sid).ok_or("missing")?.clone();
            win.app.grid.select_single_for_sheet(&sid, GridCellCoord::new(0, 0, 0));
            win.app.grid.toggle_cmd_selection(&ds, GridCellCoord::new(2, 0, 0));
        }
        stub.seed_text("888\n999");
        assert!(rt.handle_clipboard_paste(wid, None).is_err(), "discontiguous paste must error");
        let ds = rt.window(wid)?.app.document().data_sheet(&sid).ok_or("missing")?;
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(10.0));
        assert_eq!(ds.cell(CellCoord::new(1, 0, 0)).and_then(Cell::active_number), Some(20.0));
        assert_eq!(ds.cell(CellCoord::new(2, 0, 0)).and_then(Cell::active_number), Some(30.0));

        // F5/F6/F25: Blocking modal or stage-hiding overlay blocks paste, cut, copy, and copyForSlides.
        rt.window_mut(wid)?.app.grid.select_single_for_sheet(&sid, GridCellCoord::new(0, 0, 0));
        stub.seed_text("COPY_SENTINEL");
        rt.window_mut(wid)?.app.nav.gallery.open = true;
        assert!(!rt.handle_clipboard_paste(wid, None)?.handled);
        assert!(!rt.cut_selection(wid)?.handled);
        assert!(!rt.handle_clipboard_copy(wid)?.handled);
        assert!(!rt.handle_clipboard_copy_for_slides(wid, FIGURE_CLIPBOARD_DPI)?.handled);
        assert_eq!(curvebook_ui_egui::PlatformClipboardAdapter::read_text(stub.as_ref())?.text.as_deref(), Some("COPY_SENTINEL"));
        assert_eq!(
            rt.window(wid)?.app.document().data_sheet(&sid).and_then(|d| d.cell(CellCoord::new(0, 0, 0))).and_then(Cell::active_number),
            Some(10.0)
        );
        Ok(())
    }
}
